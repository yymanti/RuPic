use std::path::PathBuf;

/// 启动模式：对应 PRD 中定义的三种打开方式
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchMode {
    /// 从应用图标启动（无参数）
    Empty,
    /// 双击/快捷键打开单个图片文件
    File(PathBuf),
    /// 右键菜单打开文件夹（可选递归子文件夹）
    Dir { path: PathBuf, recursive: bool },
    /// QuickLook 风格全局空格键预览托盘守护进程
    QuickLookDaemon,
}

/// 解析命令行参数（不含 argv[0]）
pub fn parse_args<I, S>(args: I) -> LaunchMode
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut dir_arg: Option<PathBuf> = None;
    let mut positional: Option<PathBuf> = None;
    let mut recursive = false;

    let mut iter = args.into_iter().map(Into::into);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--quicklook" => {
                return LaunchMode::QuickLookDaemon;
            }
            "--dir" | "-d" => {
                if let Some(p) = iter.next() {
                    dir_arg = Some(PathBuf::from(p));
                }
            }
            "--recursive" | "-r" => {
                recursive = true;
            }
            _ if !arg.starts_with('-') && positional.is_none() => {
                positional = Some(PathBuf::from(arg));
            }
            _ => {}
        }
    }

    if let Some(path) = dir_arg {
        return LaunchMode::Dir { path, recursive };
    }

    if let Some(path) = positional {
        if path.is_dir() {
            return LaunchMode::Dir { path, recursive };
        }
        return LaunchMode::File(path);
    }

    LaunchMode::Empty
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_empty() {
        assert_eq!(parse_args(Vec::<String>::new()), LaunchMode::Empty);
    }

    #[test]
    fn test_file() {
        assert_eq!(
            parse_args(["D:\\Photos\\sample.tif"]),
            LaunchMode::File(PathBuf::from("D:\\Photos\\sample.tif"))
        );
    }

    #[test]
    fn test_dir_flag() {
        assert_eq!(
            parse_args(["--dir", "D:\\Photos"]),
            LaunchMode::Dir {
                path: PathBuf::from("D:\\Photos"),
                recursive: false,
            }
        );
        assert_eq!(
            parse_args(["-d", "D:\\Photos", "-r"]),
            LaunchMode::Dir {
                path: PathBuf::from("D:\\Photos"),
                recursive: true,
            }
        );
    }

    #[test]
    fn test_quicklook_flag() {
        assert_eq!(parse_args(["--quicklook"]), LaunchMode::QuickLookDaemon);
    }
}
