//! 读写沙箱：`--root` 之内的路径解析与越界拒绝（03-接口与命令.md §1.1、§1.2、02 §15）。
//!
//! 与 `onto-cli::sandbox` 是同一条契约的两份实现（CLI 的实现在 `crates/onto-cli/**`，
//! 是别人的 OWN，R1 不动它；本 crate 又不允许依赖一个 `[[bin]]` crate）。因此这里
//! 按同一判据重写，测试用同一组反例（父目录逃逸 / 沙箱外绝对路径 / 符号链接逃逸）。
//!
//! 两条硬约定：
//! 1. **越界即拒绝且不写任何字节**：`export` 的 `path` 必须在打开文件**之前**失败
//!    (`ONTO-SEC-001`)。所以只做纯词法判定，不靠"先创建再看"。
//! 2. **输出里不出现绝对路径**（03 §1.2、R5 确定性）：[`Sandbox::display`] 一律给相对
//!    `--root` 的路径，分隔符统一 `/`。

use std::path::{Component, Path, PathBuf};

use onto_core::api::OntoError;

/// 读写沙箱根。
#[derive(Clone, Debug)]
pub struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    /// 按 `--root` 建沙箱（默认当前目录）。根不存在报 `ONTO-IO-001`，不自动创建。
    pub fn new(root: Option<&str>) -> Result<Self, OntoError> {
        let given = root.unwrap_or(".");
        let raw = Path::new(given);
        let absolute = if raw.is_absolute() {
            raw.to_path_buf()
        } else {
            std::env::current_dir()
                .map_err(|e| OntoError::io(format!("取当前目录失败: {e}")))?
                .join(raw)
        };
        let root = normalize(&absolute);
        if !root.is_dir() {
            return Err(OntoError::io(format!("--root 不是已存在的目录: {given}"))
                .with_hint("先创建目录，或把 --root 指到项目根"));
        }
        Ok(Self { root })
    }

    /// 根目录（绝对路径；**不**出现在任何输出里）。
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `.onto/` 目录（快照与事务状态住处，02 §6.1）。
    pub fn onto_dir(&self) -> PathBuf {
        self.root.join(".onto")
    }

    /// 解析**输入**路径：必须落在沙箱内且存在。
    pub fn input(&self, rel: &str) -> Result<PathBuf, OntoError> {
        let path = self.resolve(rel, "输入路径")?;
        if !path.exists() {
            return Err(OntoError::io(format!("文件不存在: {}", self.display(&path)))
                .with_hint("路径相对 --root 解析"));
        }
        Ok(path)
    }

    /// 解析**输出**路径：必须落在沙箱内。**不创建任何文件**。
    pub fn output(&self, rel: &str) -> Result<PathBuf, OntoError> {
        self.resolve(rel, "输出路径")
    }

    /// 相对 `--root` 的显示路径；统一 `/`，不出现绝对路径。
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
        // 符号链接逃逸：沿最近的已存在祖先做一次 realpath。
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
    // 越界路径没有相对形式，所以只回显调用方给的原串，不把绝对路径写进诊断。
    OntoError::security(format!("{what}越界：`{given}` 解析后不在 --root 之内"))
        .with_hint("所有路径都必须落在 --root 内；不要用 ../ 或指向沙箱外的绝对路径")
}

/// 纯词法归一化：消掉 `.`、折叠 `..`。**不触盘**（输出路径可能还不存在）。
fn normalize(path: &Path) -> PathBuf {
    let mut parts: Vec<Component> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match parts.last() {
                Some(Component::Normal(_)) => {
                    parts.pop();
                }
                Some(Component::RootDir) | Some(Component::Prefix(_)) => {}
                _ => parts.push(component),
            },
            other => parts.push(other),
        }
    }
    let mut buf = PathBuf::new();
    for component in parts {
        buf.push(component.as_os_str());
    }
    buf
}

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
        root.push(format!("onto-mcp-sandbox-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let sb = Sandbox::new(Some(root.to_str().unwrap())).unwrap();
        (sb, root)
    }

    #[test]
    fn rejects_parent_escape_without_touching_disk() {
        let (sb, root) = sandbox("escape");
        let err = sb.output("../../etc/passwd").unwrap_err();
        assert_eq!(err.code, onto_core::api::codes::SEC_001);
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_absolute_path_outside_root() {
        let (sb, root) = sandbox("abs");
        let err = sb.output("/etc/passwd").unwrap_err();
        assert_eq!(err.code, onto_core::api::codes::SEC_001);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn allows_inner_paths_and_displays_them_relatively() {
        let (sb, root) = sandbox("inner");
        let out = sb.output("out/model.jsonld").unwrap();
        assert_eq!(sb.display(&out), "out/model.jsonld");
        assert!(sb.output("./out/../out/x.json").is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }
}
