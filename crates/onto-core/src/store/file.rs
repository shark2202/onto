//! 快照存储的目录布局与 [`FileStorage`]（`api::Storage` 的文件实现）。

use std::fs;
use std::path::{Path, PathBuf};

use crate::api::{OntoError, Storage};

use super::atomic::{atomic_write, clean_stale_tmp, content_hash};
use super::changes::{self, ChangeRecord};
use super::snapshot::{SnapshotModel, SnapshotView};

/// 项目内 `.onto/` 的路径布局（02-设计.md §6.1）。
#[derive(Clone, Debug)]
pub struct Layout {
    root: PathBuf,
}

impl Layout {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `.onto/`
    pub fn onto_dir(&self) -> PathBuf {
        self.root.join(".onto")
    }

    /// `.onto/snapshot.json`：权威派生快照。
    pub fn snapshot_path(&self) -> PathBuf {
        self.onto_dir().join("snapshot.json")
    }

    /// `.onto/changes.jsonl`：已提交变更日志。
    pub fn changes_path(&self) -> PathBuf {
        self.onto_dir().join("changes.jsonl")
    }

    /// `.onto/lock`：单写者锁。
    pub fn lock_path(&self) -> PathBuf {
        self.onto_dir().join("lock")
    }
}

/// 单文件快照存储：`.onto/snapshot.json` + `.onto/changes.jsonl`。
///
/// 写入一律走 [`atomic_write`]（临时文件 + fsync + rename），读只认 `snapshot.json`，
/// 因此残留 `.tmp` 不影响读取。
#[derive(Clone, Debug)]
pub struct FileStorage {
    layout: Layout,
}

impl FileStorage {
    /// 只记路径，不触盘。
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            layout: Layout::new(root),
        }
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// 读原始快照字节；不存在返回 `Ok(None)`（区别于「存在但读失败」）。
    ///
    /// 名字刻意**不**叫 `load_bytes`：那会与 [`Storage::load_bytes`] 同名遮蔽
    /// （具体类型上方法调用永远解析到固有方法，trait 方法只能写全路径），
    /// 见裁决 7(1) / brief #80。语义差异：`read_snapshot_bytes` 区分「不存在」与「空」，
    /// `Storage::load_bytes` 把「不存在」当错误。
    pub fn read_snapshot_bytes(&self) -> Result<Option<Vec<u8>>, OntoError> {
        let path = self.layout.snapshot_path();
        match fs::read(&path) {
            Ok(b) => Ok(Some(b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(OntoError::io(format!(
                "读取快照 {} 失败: {e}",
                path.display()
            ))),
        }
    }

    /// 已落盘快照的内容指纹（不存在为 `None`）。
    pub fn snapshot_hash(&self) -> Result<Option<String>, OntoError> {
        Ok(self.read_snapshot_bytes()?.map(|b| content_hash(&b)))
    }

    /// 原子写入快照（不碰变更日志；日志只在事务提交时追加）。
    pub fn save_model<M: SnapshotView + ?Sized>(&self, model: &M) -> Result<(), OntoError> {
        let bytes = model.to_snapshot_bytes()?;
        // 写前先校验一遍：宁可拒写，也不落一份自己都读不回来的快照。
        SnapshotModel::from_bytes(&bytes)?;
        atomic_write(&self.layout.snapshot_path(), &bytes)
    }

    /// 原子写入快照 + 追加变更日志。事务提交走这条路。
    pub fn save_model_with_change<M: SnapshotView + ?Sized>(
        &self,
        model: &M,
    ) -> Result<ChangeRecord, OntoError> {
        let bytes = model.to_snapshot_bytes()?;
        SnapshotModel::from_bytes(&bytes)?;
        let record = ChangeRecord::new(bytes.len(), content_hash(&bytes));
        atomic_write(&self.layout.snapshot_path(), &bytes)?;
        changes::append_change(&self.layout.changes_path(), &record)?;
        Ok(record)
    }

    /// 启动自检：清掉残留 `.tmp`（崩溃留下的半成品），返回被删路径。
    pub fn recover(&self) -> Result<Vec<PathBuf>, OntoError> {
        clean_stale_tmp(&self.layout.onto_dir())
    }

    /// 变更日志里的最后一条记录。
    pub fn last_change(&self) -> Option<ChangeRecord> {
        changes::last_change(&self.layout.changes_path())
    }
}

impl Storage for FileStorage {
    /// 字节级读（Q-11 裁决 2）：交出的就是落盘时的字节，一个比特都不改写。
    ///
    /// “快照不存在” 返回 `ONTO-STORE-001`，**不**返回空字节（02 §5.3 闭世界）。
    ///
    /// 「区分不存在」的那份语义在固有方法 [`FileStorage::read_snapshot_bytes`]
    /// 上（tx 记录基线靠它）。两者不同名，所以 `st.load_bytes()` 直接就是本方法。
    fn load_bytes(&self) -> Result<Vec<u8>, OntoError> {
        let path = self.layout.snapshot_path();
        let bytes = FileStorage::read_snapshot_bytes(self)?.ok_or_else(|| {
            OntoError::store(format!("快照不存在: {}", path.display()))
                .with_hint("先编译一次源文件：onto eval model.onto")
        })?;
        Ok(bytes)
    }

    /// 原子写入字节（临时文件 + fsync + rename，见 02 §6.2）。
    ///
    /// 写前先校验：字节必须能被 `SnapshotModel` 吃回去，否则拒写——
    /// 宁可不落盘，也不落一份自己都读不回来的快照。
    fn save_bytes(&self, bytes: &[u8]) -> Result<(), OntoError> {
        SnapshotModel::from_bytes(bytes)?;
        atomic_write(&self.layout.snapshot_path(), bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::codes;
    use crate::api::ModelView;
    use crate::graph::{Assertion, Entity, Graph, RelationInstance};
    use crate::schema::{Namespace, RelationDef, Schema, TypeDef, TypeKind};
    use crate::SourceSpan;
    use serde_json::json;

    /// 最小 stub 模型：不依赖 @graph 的类型，只验证存储/事务契约。
    struct StubModel {
        node_id: String,
    }

    // 显式证明：stub 确实是 `api::ModelView` 的实现体。
    fn _assert_model_view(m: &StubModel) -> &dyn ModelView {
        m
    }

    impl ModelView for StubModel {
        fn to_canonical_bytes(&self) -> Result<Vec<u8>, OntoError> {
            self.to_snapshot_bytes()
        }
    }

    impl SnapshotView for StubModel {
        fn to_snapshot_bytes(&self) -> Result<Vec<u8>, OntoError> {
            SnapshotModel::with_model(json!({ "node": self.node_id })).to_snapshot_bytes()
        }
    }

    /// 字节级读 + 自己解释：Q-11 后的读路径（存储层不再知道模型类型）。
    ///
    /// 裁决 7(1) 后固有方法已改名 `read_snapshot_bytes`，同名遮蔽消失：
    /// 这里 `st.load_bytes()` 直接解析到 `Storage::load_bytes`（返回 `Vec<u8>`）。
    fn load_via_storage(st: &FileStorage) -> Result<SnapshotModel, OntoError> {
        SnapshotModel::from_bytes(&st.load_bytes()?)
    }

    fn test_root(tag: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("onto-store-file-{}-{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn store_save_load_roundtrip_is_equivalent() {
        let root = test_root("roundtrip");
        let fs1 = FileStorage::new(&root);
        let missing = load_via_storage(&fs1)
            .err()
            .expect("空目录读快照必须是错误，不是空模型");
        assert_eq!(missing.code, codes::STORE_001);
        assert!(missing.hint.unwrap().contains("onto eval"));

        let stub = StubModel {
            node_id: "Station:1".to_string(),
        };
        fs1.save_model(&stub).expect("save_model");

        let loaded = load_via_storage(&fs1).expect("load");
        let _: &dyn ModelView = &loaded;
        // 往返等价：落盘字节 == 重新编码字节
        let bytes = fs1.read_snapshot_bytes().unwrap().unwrap();
        let model = SnapshotModel::from_bytes(&bytes).unwrap();
        assert_eq!(model.to_snapshot_bytes().unwrap(), bytes);
        assert_eq!(model.model(), &json!({"node": "Station:1"}));

        // 字节级往返：落盘字节 → 快照容器 → 重新编码，字节不变
        let saved_again = SnapshotModel::from_bytes(&bytes).unwrap();
        fs1.save_model(&saved_again).unwrap();
        assert_eq!(fs1.read_snapshot_bytes().unwrap().unwrap(), bytes);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn store_commit_writes_changes_log_and_no_tmp_residue() {
        let root = test_root("changes");
        let st = FileStorage::new(&root);
        let rec = st
            .save_model_with_change(&StubModel {
                node_id: "a".into(),
            })
            .unwrap();
        st.save_model_with_change(&StubModel {
            node_id: "b".into(),
        })
        .unwrap();

        assert_eq!(rec.bytes, st.read_snapshot_bytes().unwrap().unwrap().len());
        assert_eq!(
            st.last_change().unwrap().hash,
            content_hash(&st.read_snapshot_bytes().unwrap().unwrap())
        );
        // 事务后目录无临时文件残留
        assert!(super::super::atomic::stale_tmp_paths(&st.layout().onto_dir()).is_empty());
        assert!(st.recover().unwrap().is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn store_stale_tmp_from_crash_does_not_break_load() {
        let root = test_root("crash");
        let st = FileStorage::new(&root);
        st.save_model(&StubModel {
            node_id: "x".into(),
        })
        .unwrap();
        let good = st.read_snapshot_bytes().unwrap().unwrap();

        // 模拟崩溃：snapshot.json.tmp 留下半份内容
        let tmp = super::super::atomic::tmp_path_for(&st.layout().snapshot_path());
        fs::write(&tmp, "{\"format\":1,\"model\":{\"node\":\"half".as_bytes()).unwrap();

        // 残留 tmp 存在时快照仍可读，且读的是完整旧字节
        let loaded = load_via_storage(&st).expect("残留 tmp 不应影响读取");
        let _ = loaded;
        assert_eq!(st.read_snapshot_bytes().unwrap().unwrap(), good);

        let removed = st.recover().unwrap();
        assert_eq!(removed, vec![tmp.clone()]);
        assert!(!tmp.exists());
        assert_eq!(st.read_snapshot_bytes().unwrap().unwrap(), good);
        let _ = fs::remove_dir_all(&root);
    }

    // Q-11 裁决 2：save_bytes 写前校验——非法字节一律拒写，且拒绝时不得留下任何残留。
    #[test]
    fn store_save_bytes_rejects_invalid_bytes_without_writing() {
        let root = test_root("opaque");
        let st = FileStorage::new(&root);
        let err = <FileStorage as Storage>::save_bytes(&st, b"not a snapshot").unwrap_err();
        assert_eq!(err.code, codes::STORE_001);
        // 拒绝时不得凭空造出快照或目录内容
        assert!(st.read_snapshot_bytes().unwrap().is_none());
        assert!(super::super::atomic::stale_tmp_paths(&st.layout().onto_dir()).is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    // AC-11 的实质（brief #80 DONE 3）：Graph 的规范字节能真落盘、再读回重建 Graph，
    // 实体/关系/断言的数量与标识逐个一致，且再序列化字节与原字节相同。
    fn demo_graph() -> Graph {
        let mut schema = Schema::new("pv");
        schema.add_namespace(Namespace::new("pv", "pv", "https://example.com/pv/"));
        schema.add_type(TypeDef::new("pv:Station", "Station", TypeKind::Entity));
        schema.add_type(TypeDef::new("pv:Device", "Device", TypeKind::Entity));
        schema.add_relation(RelationDef::new(
            "pv:located_at",
            "located_at",
            "pv:Device",
            "pv:Station",
        ));

        let mut graph = Graph::new(schema);
        graph
            .add_entity(Entity::with_key("pv", "Station", "ST1"))
            .unwrap();
        let mut device = Entity::with_key("pv", "Device", "D1");
        device.properties.insert("sn".into(), json!("D1"));
        graph.add_entity(device).unwrap();
        graph
            .add_relation(RelationInstance::new(
                "pv:located_at/1",
                "located_at",
                "pv:Device/D1",
                "pv:Station/ST1",
            ))
            .unwrap();
        graph.add_assertion(
            Assertion::new("pv:Device/D1", "verified", json!(true))
                .with_evidence("E1")
                .with_span(SourceSpan::new("model.onto", 7, 1)),
        );
        graph
    }

    #[test]
    fn store_graph_canonical_bytes_roundtrip_through_disk() {
        let root = test_root("graph");
        let st = FileStorage::new(&root);
        let graph = demo_graph();
        let bytes = graph.to_canonical_bytes().unwrap();

        // 落盘走字节级入口（Storage::save_bytes 写前校验快照容器能读回）。
        st.save_bytes(&bytes).unwrap();

        // (1) 落盘字节 == 内存规范字节：存储层一个比特都不改写。
        let on_disk = st.load_bytes().unwrap();
        assert_eq!(on_disk, bytes);

        // (2) 从快照字节重建 Graph（裁决 7：from_canonical_bytes）。
        let back = Graph::from_canonical_bytes(&on_disk).expect("从快照字节重建 Graph");

        // (3) 数量一致，且不是「都为空所以相等」——先钉住非零。
        assert_eq!(graph.entity_count(), 2);
        assert_eq!(graph.relation_count(), 1);
        assert_eq!(graph.assertion_count(), 1);
        assert_eq!(back.entity_count(), graph.entity_count());
        assert_eq!(back.relation_count(), graph.relation_count());
        assert_eq!(back.assertion_count(), graph.assertion_count());

        // (4) 标识一致（字典序，与插入顺序无关）。
        assert_eq!(
            back.entity_ids().collect::<Vec<_>>(),
            graph.entity_ids().collect::<Vec<_>>()
        );
        assert_eq!(
            back.relation_ids().collect::<Vec<_>>(),
            graph.relation_ids().collect::<Vec<_>>()
        );
        assert_eq!(back.assertions(), graph.assertions());

        // (5) 互逆：重建后再序列化，字节与原字节逐字节相等（确定性，R4）。
        assert_eq!(back.to_canonical_bytes().unwrap(), bytes);
        let _ = fs::remove_dir_all(&root);
    }
}
