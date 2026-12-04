//! tx —— 事务与写冲突（R-10；02-设计.md §6.2 原子写入、§6.3 并发）。
//!
//! v1 单写者：
//! - [`WriteLock`]：`create_new`（O_EXCL）建 `.onto/lock`，占用即 `ONTO-STORE-001`；
//! - [`Transaction`]：`begin` 拿锁并记基线 → `stage` 校验 → `commit` 原子替换 + 追加日志 /
//!   `rollback` 把快照字节恢复成事务前内容。
//!
//! 回滚后的判据是**字节相等**：`content_hash(snapshot) == tx.base_hash()`。

pub mod lock;
pub mod transaction;

pub use lock::{is_locked, WriteLock};
pub use transaction::Transaction;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{codes, ModelView, OntoError};
    use crate::store::atomic::stale_tmp_paths;
    use crate::store::changes::read_changes;
    use crate::store::file::FileStorage;
    use crate::store::snapshot::SnapshotModel;
    use crate::store::SnapshotView;
    use serde_json::json;
    use std::fs;
    use std::path::PathBuf;

    /// 最小 stub 模型：故意不依赖 @graph 的类型。
    struct StubModel {
        node_id: String,
    }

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

    fn test_root(tag: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("onto-tx-{}-{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn store_transaction_rollback_restores_bytes_and_hash() {
        let root = test_root("rollback");
        let st = FileStorage::new(&root);
        st.save_model(&StubModel {
            node_id: "before".into(),
        })
        .unwrap();
        let before = st.read_snapshot_bytes().unwrap().unwrap();

        let mut tx = Transaction::begin(&st).unwrap();
        assert_eq!(tx.base_hash().unwrap(), crate::store::content_hash(&before));
        tx.stage_model(&StubModel {
            node_id: "after".into(),
        })
        .unwrap();
        // 真落盘一次，再回滚 —— 这才证明恢复路径有效
        tx.apply().unwrap();
        assert_ne!(st.read_snapshot_bytes().unwrap().unwrap(), before);
        assert!(is_locked(&st.layout().lock_path()), "事务期间必须持锁");

        tx.rollback().unwrap();

        assert_eq!(st.read_snapshot_bytes().unwrap().unwrap(), before);
        assert_eq!(
            st.snapshot_hash().unwrap().unwrap(),
            crate::store::content_hash(&before),
            "回滚后快照字节哈希必须与事务前一致"
        );
        assert!(!is_locked(&st.layout().lock_path()), "回滚必须释放锁");
        assert!(stale_tmp_paths(&st.layout().onto_dir()).is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn store_transaction_rejects_invalid_data_without_touching_snapshot() {
        let root = test_root("invalid");
        let st = FileStorage::new(&root);
        st.save_model(&StubModel {
            node_id: "keep".into(),
        })
        .unwrap();
        let before = st.read_snapshot_bytes().unwrap().unwrap();

        let mut tx = Transaction::begin(&st).unwrap();
        let err = tx.stage_bytes(b"{\"format\":1,\"model\":".to_vec()).unwrap_err();
        assert_eq!(err.code, codes::STORE_001);
        assert_eq!(
            tx.stage_bytes(br#"{"format":9,"model":{}}"#.to_vec())
                .unwrap_err()
                .code,
            codes::STORE_001
        );
        assert!(tx.staged_bytes().is_none());
        assert_eq!(st.read_snapshot_bytes().unwrap().unwrap(), before, "非法数据不得落盘");

        tx.rollback().unwrap();
        assert_eq!(st.snapshot_hash().unwrap().unwrap(), crate::store::content_hash(&before));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn store_transaction_is_single_writer() {
        let root = test_root("lock");
        let st = FileStorage::new(&root);
        let tx = Transaction::begin(&st).unwrap();

        let err = Transaction::begin(&st).unwrap_err();
        assert_eq!(err.code, codes::STORE_001);
        assert!(err.hint.unwrap().contains(".onto/lock"));

        tx.rollback().unwrap();
        // 锁释放后可以再开
        let tx2 = Transaction::begin(&st).unwrap();
        tx2.rollback().unwrap();
        assert!(!is_locked(&st.layout().lock_path()));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn store_transaction_commit_writes_snapshot_and_change_log() {
        let root = test_root("commit");
        let st = FileStorage::new(&root);
        st.save_model(&StubModel {
            node_id: "v1".into(),
        })
        .unwrap();

        let mut tx = Transaction::begin(&st).unwrap();
        tx.stage_model(&StubModel {
            node_id: "v2".into(),
        })
        .unwrap();
        let staged = tx.staged_bytes().unwrap().to_vec();
        tx.commit().unwrap();

        assert_eq!(st.read_snapshot_bytes().unwrap().unwrap(), staged);
        let log = read_changes(&st.layout().changes_path());
        assert_eq!(log.len(), 1, "一次提交一条日志");
        assert_eq!(log[0].hash, crate::store::content_hash(&staged));
        assert_eq!(log[0].bytes, staged.len());
        assert!(!is_locked(&st.layout().lock_path()), "提交后必须释放锁");
        assert!(stale_tmp_paths(&st.layout().onto_dir()).is_empty(), "不得残留 .tmp");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn store_transaction_drop_rolls_back_uncommitted_work() {
        let root = test_root("drop");
        let st = FileStorage::new(&root);
        st.save_model(&StubModel {
            node_id: "keep".into(),
        })
        .unwrap();
        let before = st.read_snapshot_bytes().unwrap().unwrap();
        {
            let mut tx = Transaction::begin(&st).unwrap();
            tx.stage_model(&StubModel {
                node_id: "ghost".into(),
            })
            .unwrap();
            tx.apply().unwrap();
            // 不 commit 也不 rollback，直接 drop
        }
        assert_eq!(st.read_snapshot_bytes().unwrap().unwrap(), before);
        assert!(!is_locked(&st.layout().lock_path()));
        let _ = fs::remove_dir_all(&root);
    }
}
