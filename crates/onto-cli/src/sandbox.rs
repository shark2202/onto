//! 读写沙箱：`--root` 之内的相对路径解析与越界拒绝（03-接口与命令.md §1.1、§1.2）。
//!
//! 两条硬约定：
//! 1. **越界即拒绝且不写任何字节**：`--out ../../etc/passwd` 必须在打开文件之前就失败
//!    （03 §2.3 退出码 5，`ONTO-SEC-001`）。因此本模块只做**纯词法**判定，不依赖
//!    "先创建再看"这种会产生副作用的做法。
//! 2. **输出里不出现绝对路径**（03 §1.2）：[`Sandbox::display`] 一律给出相对 `--root`
//!    的路径，分隔符统一为 `/`，保证跨机器可比的确定性输出（R4）。

use std::path::{Component, Path, PathBuf};

use onto_core::api::OntoError;

/// 读写沙箱根。
#[derive(Clone, Debug)]
pub struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    /// 按 `--root` 建沙箱（默认当前目录）。根不存在时报 `ONTO-IO-001`，不自动创建。
    pub fn new(root: Option<&str>) -> Result<Self, OntoError> {
        let given = root.unwrap_or(".");
        let root = Path::new(given);
        let root = if root.is_absolute() {
            root.to_path_buf()
        } else {
            std::env::current_dir()
                .map_err(|e| OntoError::io(format!("取当前目录失败: {e}")))?
                .join(root)
        };
        let root = normalize(&root);
        if !root.is_dir() {
            return Err(OntoError::io(format!(
                "--root 不是已存在的目录: {}",
                given
            ))
            .with_hint("先创建目录，或把 --root 指到项目根"));
        }
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 解析一个**输入**路径：必须落在沙箱内。
    pub fn input(&self, rel: &str) -> Result<PathBuf, OntoError> {
        let path = self.input_path(rel)?;
        if !path.exists() {
            return Err(OntoError::io(format!("文件不存在: {}", self.display(&path))).with_hint(
                "路径相对 --root 解析；用 tests/fixtures/ 下的样本先跑通",
            ));
        }
        Ok(path)
    }

    /// 解析一个**输入**路径：必须落在沙箱内，但**不查存在性**。
    ///
    /// 存在性由调用方判：快照读入走存储适配器（03 §1.1 `--adapter`），而 `stub` 是
    /// 进程内存储——先拿文件系统查存在性，就会把「内存快照不存在」误报成
    /// 「文件不存在」，换了载体却报同一句话（R3：诊断要指向真正的原因）。
    /// 越界判定与 [`Sandbox::input`] 完全一致（纯词法 + 符号链接祖先 realpath）。
    pub fn input_path(&self, rel: &str) -> Result<PathBuf, OntoError> {
        self.resolve(rel, "输入路径")
    }

    /// 解析一个**输出**路径：必须落在沙箱内。**不创建任何文件**。
    pub fn output(&self, rel: &str) -> Result<PathBuf, OntoError> {
        self.resolve(rel, "输出路径")
    }

    /// `.onto/` 目录（快照与事务状态都住在这里）。
    pub fn onto_dir(&self) -> PathBuf {
        self.root.join(".onto")
    }

    /// 相对 `--root` 的显示路径；统一 `/` 分隔，**不出现绝对路径**（R4）。
    pub fn display(&self, path: &Path) -> String {
        match path.strip_prefix(&self.root) {
            Ok(rest) => join_components(rest),
            Err(_) => join_components(path),
        }
    }

    fn resolve(&self, rel: &str, what: &str) -> Result<PathBuf, OntoError> {
        let raw = Path::new(rel);
        let candidate = if raw.is_absolute() {
            normalize(raw)
        } else {
            normalize(&self.root.join(raw))
        };
        if !candidate.starts_with(&self.root) || candidate == self.root {
            return Err(escape_error(what, rel));
        }
        // 符号链接逃逸：沿已有祖先做一次 realpath（不存在的尾部按词法判，已在上面查过）。
        if let Some(existing) = existing_ancestor(&candidate) {
            let real = existing
                .canonicalize()
                .map_err(|e| OntoError::io(format!("解析路径失败: {e}")))?;
            let real_root = self
                .root
                .canonicalize()
                .map_err(|e| OntoError::io(format!("解析 --root 失败: {e}")))?;
            if !real.starts_with(&real_root) {
                return Err(escape_error(what, rel));
            }
        }
        Ok(candidate)
    }
}

fn escape_error(what: &str, given: &str) -> OntoError {
    // 03 §1.2：输出里的路径一律相对 --root。越界路径本来就没有相对形式，
    // 所以只回显调用方给的原串，**不**把绝对路径写进诊断（诊断会进 JSON 信封）。
    OntoError::security(format!("{what}越界：`{given}` 解析后不在 --root 之内"))
    .with_hint("所有路径都必须落在 --root 内；不要用 ../ 或指向沙箱外的绝对路径")
}

/// 纯词法归一化：消掉 `.`、把 `..` 折叠掉。**不触盘**（输出路径可能还不存在）。
fn normalize(path: &Path) -> PathBuf {
    let mut out: Vec<Component> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match out.last() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir) | Some(Component::Prefix(_)) => {}
                _ => out.push(component),
            },
            other => out.push(other),
        }
    }
    let mut buf = PathBuf::new();
    for component in out {
        buf.push(component.as_os_str());
    }
    buf
}

/// 自身或最近的已存在祖先（用于符号链接逃逸检查）。
fn existing_ancestor(path: &Path) -> Option<PathBuf> {
    let mut cur = Some(path);
    while let Some(p) = cur {
        if p.exists() {
            return Some(p.to_path_buf());
        }
        cur = p.parent();
    }
    None
}

fn join_components(path: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(s) => parts.push(s.to_string_lossy().replace('\\', "/")),
            Component::RootDir => parts.clear(),
            Component::ParentDir => parts.push("..".to_string()),
            Component::CurDir => {}
            Component::Prefix(s) => parts.push(s.as_os_str().to_string_lossy().replace('\\', "/")),
        }
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox(tag: &str) -> (Sandbox, PathBuf) {
        let mut root = std::env::temp_dir();
        root.push(format!("onto-cli-sandbox-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let sb = Sandbox::new(Some(root.to_str().unwrap())).unwrap();
        (sb, root)
    }

    #[test]
    fn sandbox_rejects_parent_escape_before_touching_disk() {
        let (sb, root) = sandbox("escape");
        let err = sb.output("../../etc/passwd").unwrap_err();
        assert_eq!(err.code, onto_core::api::codes::SEC_001);
        // 一个字节都没写：沙箱外没有新文件，沙箱内也没有
        assert!(!Path::new("/etc/passwd.onto").exists());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sandbox_rejects_absolute_path_outside_root() {
        let (sb, root) = sandbox("abs");
        let err = sb.output("/etc/passwd").unwrap_err();
        assert_eq!(err.code, onto_core::api::codes::SEC_001);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sandbox_allows_inner_paths_and_displays_them_relatively() {
        let (sb, root) = sandbox("inner");
        let out = sb.output("out/model.jsonld").unwrap();
        assert_eq!(sb.display(&out), "out/model.jsonld");
        assert!(sb.output("./out/../out/x.json").is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }
}
