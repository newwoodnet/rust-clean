// SPDX-License-Identifier: LicenseRef-MITNC-1.1
// Rights-Reserved: TDM reserved under EU 2019/790 Art. 4(3), subject to LICENSE

use std::collections::HashSet;
use std::env;
use std::fs;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_DEPTH: usize = 32;

#[derive(Clone, Copy, PartialEq)]
enum Scope {
    Project,
    Global,
    All,
}

#[derive(Clone)]
struct Item {
    label: &'static str,
    path: PathBuf,
    /// 清单里显示的路径：项目条目相对当前目录，全局缓存条目相对 ~/.cargo。
    display: String,
    size: u64,
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();

    // 不带任何参数：进入交互式菜单
    if args.is_empty() {
        return interactive(None);
    }

    let mut dry_run = false;
    let mut yes = false;
    let mut positional: Vec<String> = Vec::new();

    for a in &args {
        match a.as_str() {
            "--dry-run" | "-n" => dry_run = true,
            "--yes" | "-y" => yes = true,
            "--help" | "-h" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            "--version" | "-V" | "-v" => {
                println!("rust-clean {VERSION}");
                return ExitCode::SUCCESS;
            }
            other if other.starts_with('-') => {
                eprintln!("未知选项: {other}");
                eprintln!("运行 `rust-clean --help` 查看用法");
                return ExitCode::from(2);
            }
            other => positional.push(other.to_string()),
        }
    }

    let Some(cmd_owned) = positional.first().cloned() else {
        return interactive(None);
    };
    let cmd = cmd_owned.as_str();
    if cmd == "help" {
        print_help();
        return ExitCode::SUCCESS;
    }

    match cmd {
        "project" | "scan" => {
            let Some(root) = resolve_root(positional.get(1).map(String::as_str)) else {
                return ExitCode::from(2);
            };
            run_clean(Scope::Project, Some(&root), dry_run || cmd == "scan", yes, false)
        }
        "global" => run_clean(Scope::Global, None, dry_run, yes, false),
        "all" => {
            let Some(root) = resolve_root(positional.get(1).map(String::as_str)) else {
                return ExitCode::from(2);
            };
            run_clean(Scope::All, Some(&root), dry_run, yes, false)
        }
        other => {
            // 只给了一个目录：直接进入交互菜单，并把该目录设为当前目录。
            let candidate = normalize_path_arg(other);
            let path = PathBuf::from(&candidate);
            if path.is_dir() {
                let dir = fs::canonicalize(&path).map(pretty_path).unwrap_or(path);
                return interactive(Some(dir));
            }
            eprintln!("未知命令或目录不存在: {other}");
            eprintln!("用法: rust-clean [目录]");
            eprintln!("或:   rust-clean project|scan|global|all ...");
            eprintln!("运行 `rust-clean --help` 查看完整用法");
            ExitCode::from(2)
        }
    }
}

// ---------------------------------------------------------------------------
// 交互式菜单
// ---------------------------------------------------------------------------

fn interactive(start: Option<PathBuf>) -> ExitCode {
    let ansi = io::stdout().is_terminal();
    let mut selected =
        start.unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    loop {
        clear_screen(ansi);
        print_banner();
        println!("  当前目录: {}", selected.display());
        println!();
        println!("  [1] 扫描当前目录（只查看，不删除）");
        println!("  [2] 清理当前目录的 target/ 构建产物");
        println!("  [3] 清理 Cargo 全局缓存");
        println!("  [4] 清理全部（当前目录 target/ + 全局缓存）");
        println!("  [5] 选择其他目录并扫描（可输入相对路径）");
        println!("  [6] 选择其他目录并清理 target/（可输入相对路径）");
        println!("  [7] 使用说明");
        println!("  [0] 退出");
        println!("----------------------------------------------");
        println!("  注意：删除不可恢复（不进回收站），执行前会展示风险与损失。");
        print!("请输入编号并回车: ");
        let _ = io::stdout().flush();

        let Some(input) = read_line() else {
            println!();
            break;
        };

        match input.as_str() {
            "0" | "q" | "Q" | "exit" => break,
            "1" => action_flow(Scope::Project, &selected, false),
            "2" => action_flow(Scope::Project, &selected, true),
            "3" => action_flow(Scope::Global, &selected, true),
            "4" => action_flow(Scope::All, &selected, true),
            "5" | "6" => {
                let scan_only = input == "5";
                print!("请输入目录路径（直接回车使用当前目录，输入 0 返回主菜单）: ");
                let _ = io::stdout().flush();
                let Some(p) = read_line() else { break };
                if p == "0" {
                    continue;
                }
                let p = normalize_path_arg(&p);
                // 直接回车 = 继续使用当前目录；相对路径以菜单里的“当前目录”为基准。
                let dir = if p.is_empty() {
                    selected.clone()
                } else {
                    let candidate = PathBuf::from(&p);
                    if candidate.is_absolute() {
                        candidate
                    } else {
                        selected.join(candidate)
                    }
                };
                if !dir.is_dir() {
                    println!("目录不存在: {}", dir.display());
                    std::thread::sleep(std::time::Duration::from_millis(900));
                    continue;
                }
                selected = fs::canonicalize(&dir).map(pretty_path).unwrap_or(dir);
                action_flow(Scope::Project, &selected, !scan_only);
            }
            "7" => loop {
                clear_screen(ansi);
                print_help();
                println!();
                print!("输入 1 再看一次使用说明，输入 0 返回主菜单: ");
                let _ = io::stdout().flush();
                let Some(x) = read_line() else { break };
                if x != "1" {
                    break;
                }
            },
            other => {
                println!("无效输入: {other}（请输入菜单中的编号）");
                std::thread::sleep(std::time::Duration::from_millis(900));
            }
        }
    }

    clear_screen(ansi);
    println!("已退出 rust-clean。");
    ExitCode::SUCCESS
}

fn clear_screen(ansi: bool) {
    if ansi {
        print!("\x1b[2J\x1b[H");
        let _ = io::stdout().flush();
    }
}

fn print_banner() {
    println!("==============================================");
    println!("  rust-clean {VERSION}  -  Rust 清理工具");
    println!("==============================================");
}

enum NextStep {
    Rescan,
    Clean,
    Back,
}

/// 执行一次扫描或清理后进入“下一步”菜单，直到用户选择返回主菜单。
fn action_flow(scope: Scope, selected: &Path, mut clean: bool) {
    loop {
        if clean {
            let _ = run_clean(scope, Some(selected), false, false, true);
        } else {
            let _ = run_clean(scope, Some(selected), true, true, false);
        }
        match next_step_menu(scope) {
            NextStep::Rescan => clean = false,
            NextStep::Clean => clean = true,
            NextStep::Back => break,
        }
    }
}

fn next_step_menu(scope: Scope) -> NextStep {
    let (scan_label, clean_label) = match scope {
        Scope::Project => (
            "再扫描一次当前目录（只查看，不删除）",
            "清理当前目录的 target/（选择编号后确认）",
        ),
        Scope::Global => (
            "再扫描一次 Cargo 全局缓存（只查看，不删除）",
            "清理 Cargo 全局缓存（选择编号后确认）",
        ),
        Scope::All => (
            "再扫描一次（当前目录 + 全局缓存，只查看）",
            "清理全部（当前目录 + 全局缓存，选择编号后确认）",
        ),
    };
    loop {
        println!();
        println!("下一步可以：");
        println!("  [1] {scan_label}");
        println!("  [2] {clean_label}");
        println!("  [3] 返回主菜单");
        print!("请输入 1/2/3 并回车: ");
        let _ = io::stdout().flush();
        let Some(x) = read_line() else {
            return NextStep::Back;
        };
        match x.as_str() {
            "1" => return NextStep::Rescan,
            "2" => return NextStep::Clean,
            "3" | "0" | "q" | "Q" | "返回" => return NextStep::Back,
            other => println!("无效输入: {other}（请输入 1、2 或 3）"),
        }
    }
}

/// 读取一行输入（去掉首尾空白）。EOF 返回 None。
fn read_line() -> Option<String> {
    let mut s = String::new();
    match io::stdin().read_line(&mut s) {
        Ok(0) => None,
        Ok(_) => Some(s.trim().to_string()),
        Err(_) => None,
    }
}

/// 清理命令行传入的路径：去掉首尾引号/空白（包括 PowerShell 5 把
/// `\'` 错传成尾部 `"` 的残留），以及末尾多余的路径分隔符（保留 `C:\` 根路径）。
fn normalize_path_arg(s: &str) -> String {
    let mut out = s
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .trim()
        .to_string();
    while out.len() > 3 && (out.ends_with('\\') || out.ends_with('/')) {
        out.pop();
    }
    out
}

// ---------------------------------------------------------------------------
// 清理逻辑
// ---------------------------------------------------------------------------

fn run_clean(
    scope: Scope,
    root: Option<&Path>,
    dry_run: bool,
    assume_yes: bool,
    select: bool,
) -> ExitCode {
    let mut items: Vec<Item> = Vec::new();

    if matches!(scope, Scope::Project | Scope::All) {
        let Some(root) = root else {
            eprintln!("缺少目录路径");
            return ExitCode::from(2);
        };
        collect_root_target(root, &mut items);
    }
    if matches!(scope, Scope::Global | Scope::All) {
        collect_global(&mut items);
    }

    if items.is_empty() {
        println!("没有可清理的内容。");
        return ExitCode::SUCCESS;
    }

    for item in &mut items {
        item.size = dir_size(&item.path);
    }

    let total_all: u64 = items.iter().map(|i| i.size).sum();
    println!(
        "找到 {} 项，共 {}：",
        items.len(),
        format_size(total_all)
    );
    for (i, item) in items.iter().enumerate() {
        println!(
            "  {:>2}) [{}] {}  ({})",
            i + 1,
            item.label,
            item.display,
            format_size(item.size)
        );
    }

    if dry_run {
        println!("预览模式：未删除任何内容。");
        return ExitCode::SUCCESS;
    }

    let total_count = items.len();
    // 交互式清理：让用户先勾选要清理哪几项（直接回车 = 全不选 = 取消）。
    let chosen: Vec<Item> = if select && !assume_yes && total_count > 1 {
        match choose_items(&items) {
            Some(indices) => indices.into_iter().map(|i| items[i].clone()).collect(),
            None => {
                println!("没有选择任何项，未删除任何内容。");
                return ExitCode::SUCCESS;
            }
        }
    } else {
        items
    };

    let total: u64 = chosen.iter().map(|i| i.size).sum();
    if select && !assume_yes && chosen.len() < total_count {
        println!();
        println!("你选择了 {} 项，共 {}：", chosen.len(), format_size(total));
        for item in &chosen {
            println!(
                "  [{}] {}  ({})",
                item.label,
                item.display,
                format_size(item.size)
            );
        }
    }

    print_risks(scope, &chosen, total);

    if !assume_yes {
        print!(
            "确认永久删除这 {} 项（共 {}）？输入 y 继续 [y/N] ",
            chosen.len(),
            format_size(total)
        );
        let _ = io::stdout().flush();
        let Some(answer) = read_line() else {
            println!("已取消。");
            return ExitCode::SUCCESS;
        };
        if !matches!(answer.as_str(), "y" | "Y" | "yes" | "YES" | "Yes") {
            println!("已取消。");
            return ExitCode::SUCCESS;
        }
    }

    let mut freed: u64 = 0;
    let mut failed = 0usize;
    for item in &chosen {
        match remove_dir(&item.path) {
            Ok(()) => {
                freed += item.size;
                println!("已删除 {}", item.display);
            }
            Err(e) => {
                failed += 1;
                eprintln!("删除失败 {}: {e}", item.path.display());
            }
        }
    }

    println!(
        "完成。已释放 {}，失败 {} 项。",
        format_size(freed),
        failed
    );

    // 清理完成后自动重新扫描同一范围，确认是否真的清理干净。
    verify_cleanup(scope, root, &chosen);

    if failed > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

/// 清理后重新扫描同一范围，向用户报告：
/// 1) 选中的项是否确实全部消失（没有残留）
/// 2) 当前范围内是否还有未选择的项
fn verify_cleanup(scope: Scope, root: Option<&Path>, chosen: &[Item]) {
    let mut remaining: Vec<Item> = Vec::new();
    if matches!(scope, Scope::Project | Scope::All) {
        if let Some(root) = root {
            collect_root_target(root, &mut remaining);
        }
    }
    if matches!(scope, Scope::Global | Scope::All) {
        collect_global(&mut remaining);
    }
    for item in &mut remaining {
        item.size = dir_size(&item.path);
    }

    let chosen_paths: HashSet<&Path> = chosen.iter().map(|i| i.path.as_path()).collect();
    let still_there: Vec<&Item> = remaining
        .iter()
        .filter(|i| chosen_paths.contains(i.path.as_path()))
        .collect();
    let kept: Vec<&Item> = remaining
        .iter()
        .filter(|i| !chosen_paths.contains(i.path.as_path()))
        .collect();
    let kept_total: u64 = kept.iter().map(|i| i.size).sum();

    println!();
    println!("================ 清理验证（重新扫描） ================");
    if still_there.is_empty() {
        println!("[通过] 选中的 {} 项已全部删除。", chosen.len());
    } else {
        let total: u64 = still_there.iter().map(|i| i.size).sum();
        println!(
            "[未通过] 选中的 {} 项中仍有 {} 项存在（共 {}），没有删干净（可能被占用或权限不足）：",
            chosen.len(),
            still_there.len(),
            format_size(total)
        );
        for item in &still_there {
            println!(
                "   - [{}] {}  ({})",
                item.label,
                item.display,
                format_size(item.size)
            );
        }
    }

    if kept.is_empty() {
        if still_there.is_empty() {
            println!("[通过] 当前范围内已找不到任何可清理项，已清理干净。");
        } else {
            println!("[提示] 除此之外没有其他待清理项。");
        }
    } else {
        println!(
            "[提示] 当前范围内还有 {} 项未选择，仍然保留（共 {}）：",
            kept.len(),
            format_size(kept_total)
        );
        for item in &kept {
            println!(
                "   - [{}] {}  ({})",
                item.label,
                item.display,
                format_size(item.size)
            );
        }
        println!("       如需继续清理，可在下一步菜单选 [2] 再次清理。");
    }
    println!("======================================================");
}

/// 让用户从清单中选要清理的项目。返回选中的下标（0 开始，升序、去重）；
/// 返回 None 表示取消。
fn choose_items(items: &[Item]) -> Option<Vec<usize>> {
    println!();
    println!("请选择要清理哪几项（只清理选中的，未选中的保持不动）：");
    println!("  多个编号用空格或逗号分隔，例如: 1 3 5  或  1,3,5");
    println!("  也可以写范围，例如: 1-3");
    println!("  all = 全选；直接回车或输入 none = 不清理");
    loop {
        print!("你的选择: ");
        let _ = io::stdout().flush();
        let Some(line) = read_line() else {
            return None;
        };
        let t = line.trim().to_ascii_lowercase();
        if t.is_empty() || matches!(t.as_str(), "none" | "no" | "n" | "q" | "取消") {
            return None;
        }
        if matches!(t.as_str(), "all" | "a" | "*" | "全部" | "全选") {
            return Some((0..items.len()).collect());
        }
        match parse_selection(&t, items.len()) {
            Ok(v) if !v.is_empty() => return Some(v),
            Ok(_) => println!("未选择任何有效编号，请重新输入。"),
            Err(msg) => println!("{msg}（输入 none 或直接回车取消）"),
        }
    }
}

/// 解析形如 "1 3 5"、"1,3,5"、"1-3"、"1-2 5" 的选择。
/// 返回升序、去重的 0 基下标；输入非法时返回中文错误信息。
fn parse_selection(input: &str, count: usize) -> Result<Vec<usize>, String> {
    let mut picked = vec![false; count];
    for token in input.split(|c: char| {
        c.is_whitespace() || c == ',' || c == '，' || c == '、' || c == ';' || c == '；'
    }) {
        if token.is_empty() {
            continue;
        }
        let (start, end) = if let Some((a, b)) = token.split_once('-') {
            let a: usize = a
                .parse()
                .map_err(|_| format!("无效编号范围 `{token}`"))?;
            let b: usize = b
                .parse()
                .map_err(|_| format!("无效编号范围 `{token}`"))?;
            if a == 0 || b == 0 || a > count || b > count || a > b {
                return Err(format!(
                    "编号范围 `{token}` 超出有效范围 1-{count}（且起止要从小到大）"
                ));
            }
            (a, b)
        } else {
            let n: usize = token.parse().map_err(|_| format!("无效编号 `{token}`"))?;
            if n == 0 || n > count {
                return Err(format!("编号 `{token}` 超出有效范围 1-{count}"));
            }
            (n, n)
        };
        for i in start..=end {
            picked[i - 1] = true;
        }
    }
    Ok(picked
        .into_iter()
        .enumerate()
        .filter_map(|(i, on)| on.then_some(i))
        .collect())
}

fn resolve_root(arg: Option<&str>) -> Option<PathBuf> {
    let root = match arg {
        Some(p) => PathBuf::from(normalize_path_arg(p)),
        None => env::current_dir().ok()?,
    };
    if !root.exists() {
        eprintln!("路径不存在: {}", root.display());
        return None;
    }
    let root = fs::canonicalize(&root).unwrap_or(root);
    Some(pretty_path(root))
}

/// Windows canonicalize 会返回 `\\?\C:\...` 前缀，去掉它让输出更易读。
fn pretty_path(p: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(s) = p.to_str() {
            if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
                return PathBuf::from(format!(r"\\{rest}"));
            }
            if let Some(rest) = s.strip_prefix(r"\\?\") {
                return PathBuf::from(rest);
            }
        }
    }
    p
}

/// 如果 `root` 本身是 target 目录就直接加入；如果它是 Cargo 项目就加入
/// `root/target`；否则递归扫描子目录。
fn collect_root_target(root: &Path, items: &mut Vec<Item>) {
    if root.file_name().map(|n| n == "target").unwrap_or(false) {
        if root.is_dir() && !is_symlink(root) {
            items.push(Item {
                label: "target",
                path: root.to_path_buf(),
                display: "target".to_string(),
                size: 0,
            });
        }
        return;
    }
    collect_targets(root, root, 0, items);
}

fn collect_targets(root: &Path, base: &Path, depth: usize, items: &mut Vec<Item>) {
    if depth > MAX_DEPTH {
        return;
    }

    if root.join("Cargo.toml").is_file() {
        let target = root.join("target");
        if target.is_dir() && !is_symlink(&target) {
            let display = relative_display(&target, base);
            items.push(Item {
                label: "target",
                path: target,
                display,
                size: 0,
            });
        }
    }

    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if matches!(
            name.as_ref(),
            ".git" | "node_modules" | "target" | "__pycache__" | ".opencode"
        ) {
            continue;
        }
        collect_targets(&entry.path(), base, depth + 1, items);
    }
}

/// 显示用路径：在 `base` 之下则显示相对路径，否则退回完整路径。
fn relative_display(path: &Path, base: &Path) -> String {
    match path.strip_prefix(base) {
        Ok(rel) if !rel.as_os_str().is_empty() => rel.display().to_string(),
        _ => path.display().to_string(),
    }
}

fn cargo_home() -> Option<PathBuf> {
    if let Some(dir) = env::var_os("CARGO_HOME") {
        if !dir.is_empty() {
            return Some(PathBuf::from(dir));
        }
    }
    let home = env::var_os("USERPROFILE").or_else(|| env::var_os("HOME"))?;
    Some(PathBuf::from(home).join(".cargo"))
}

fn collect_global(items: &mut Vec<Item>) {
    let Some(home) = cargo_home() else {
        eprintln!("无法确定 CARGO_HOME");
        return;
    };
    let candidates = [
        ("registry-cache", home.join("registry").join("cache")),
        ("registry-src", home.join("registry").join("src")),
        ("git-db", home.join("git").join("db")),
        ("git-checkouts", home.join("git").join("checkouts")),
    ];
    let using_default_home = env::var_os("CARGO_HOME")
        .map(|v| v.is_empty())
        .unwrap_or(true);
    for (label, path) in candidates {
        if path.is_dir() && !is_symlink(&path) {
            let rel = relative_display(&path, &home);
            let display = if rel == path.display().to_string() {
                rel
            } else if using_default_home {
                format!(r"~\.cargo\{rel}")
            } else {
                format!(r"CARGO_HOME\{rel}")
            };
            items.push(Item {
                label,
                path,
                display,
                size: 0,
            });
        }
    }
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

/// 迭代计算目录大小，跳过符号链接，避免越界统计。
fn dir_size(root: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let file_type = meta.file_type();
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                stack.push(entry.path());
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

fn remove_dir(path: &Path) -> io::Result<()> {
    let mut last_err = None;
    for attempt in 0..3 {
        match fs::remove_dir_all(path) {
            Ok(()) => return Ok(()),
            Err(e) => {
                if e.kind() == io::ErrorKind::NotFound {
                    return Ok(());
                }
                last_err = Some(e);
                if attempt < 2 {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    let _ = make_writable_recursive(path);
                }
            }
        }
    }
    Err(last_err.unwrap_or_else(|| io::Error::other("remove_dir_all failed")))
}

#[cfg(windows)]
fn make_writable_recursive(root: &Path) {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
    let mut stack = vec![root.to_path_buf()];
    while let Some(p) = stack.pop() {
        if let Ok(meta) = fs::symlink_metadata(&p) {
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.file_attributes() & FILE_ATTRIBUTE_READONLY != 0 {
                let mut perms = meta.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                perms.set_readonly(false);
                let _ = fs::set_permissions(&p, perms);
            }
            if meta.is_dir() {
                if let Ok(entries) = fs::read_dir(&p) {
                    for entry in entries.flatten() {
                        stack.push(entry.path());
                    }
                }
            }
        }
    }
}

#[cfg(not(windows))]
fn make_writable_recursive(_root: &Path) {}

fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// 在删除前展示本次操作会造成什么损失、有哪些风险。
fn print_risks(scope: Scope, items: &[Item], total: u64) {
    let project_bytes: u64 = items
        .iter()
        .filter(|i| i.label == "target")
        .map(|i| i.size)
        .sum();
    let global_bytes = total.saturating_sub(project_bytes);
    let project_count = items.iter().filter(|i| i.label == "target").count();

    println!();
    println!("[!] 删除风险与损失提示（请先读完再确认）");

    if project_bytes > 0 {
        println!(
            "  - target/ 编译缓存：将永久删除 {} 个目录，共 {}",
            project_count,
            format_size(project_bytes)
        );
        println!("      * 损失：已编译的依赖、增量编译缓存、二进制/库/测试产物、生成的文档等；");
        println!("      * 影响：下次 cargo build / cargo test 需要从头重新编译，耗时可能从几秒到数十分钟；");
        println!("      * 不删：源代码、Cargo.toml、Cargo.lock 以及 target/ 之外的文件；");
        println!("      * 若 target/ 里有你想保留的可执行文件或发布包，请先复制备份。");
    }

    if global_bytes > 0 {
        println!(
            "  - Cargo 全局缓存：将永久删除 {}",
            format_size(global_bytes)
        );
        println!("      * 损失：已下载的 .crate 压缩包、已解压的 crate 源码、git 依赖的 db 与 checkout；");
        println!("      * 影响：下次构建必须联网重新下载并解压，离线或内网环境会构建失败，还会消耗流量和时间；");
        println!("      * 风险：若有 cargo 正在运行，当前构建可能失败，部分文件可能因被占用而删除失败。");
    }

    if matches!(scope, Scope::Project | Scope::All) && project_count > 0 {
        println!("  - 扫描范围：所选目录及其所有子目录中的 Cargo 项目都会被清理；");
        println!("      如果该目录下有不打算清理的项目，请先取消，改用更具体的目录。");
    }

    println!("  - 以上删除均不进入回收站，无法撤销；只能重新编译或重新下载恢复。");
}

fn print_help() {
    println!(
        "rust-clean {VERSION} - 安全清理 Rust 构建产物与 Cargo 缓存

用法:
  rust-clean                  进入交互式菜单（推荐，按编号选择操作）
  rust-clean [DIR]            进入交互式菜单，并把 DIR 设为当前目录
                              （之后菜单里的 1/2/4 都针对 DIR）
  rust-clean project [PATH]   清理 PATH 下所有 Cargo 项目的 target/（默认当前目录）
  rust-clean global           清理 Cargo 全局缓存（registry cache/src、git db/checkouts）
  rust-clean all [PATH]       以上两者都清理
  rust-clean scan [PATH]      只查看将清理什么，不删除

选项:
  -n, --dry-run   只预览，不删除任何内容
  -y, --yes       跳过确认，直接删除
  -h, --help      显示本帮助
  -v, -V, --version   显示版本

交互菜单:
  1  扫描当前目录（只看不删）
  2  清理当前目录的 target/
  3  清理 Cargo 全局缓存
  4  清理全部（当前目录 target/ + 全局缓存）
  5  选择其他目录并扫描
  6  选择其他目录并清理 target/
  7  使用说明
  0  退出

下一步菜单:
  * 每次扫描或清理结束后，不会只让你“按回车返回”，而是提供选择：
      [1] 再扫描一次
      [2] 清理 / 再次清理（选择编号后确认）
      [3] 返回主菜单
    输入 1/2/3 并回车即可。清理操作仍会先列清单→选编号→风险提示→y/N 确认。
  * 风险与损失提示只在“选定要删除的项之后、输入 y 确认之前”显示；
    扫描（1/5）和 scan / --dry-run 预览不显示该提示。

交互式清理的选择:
  * 选项 2/3/4/6 会先把找到的每一项按编号列出，然后让你选择要清理哪几项：
      1 3 5      清理第 1、3、5 项
      1,3,5      同上（逗号、中文逗号、顿号都支持）
      1-3        清理第 1 到 3 项
      all        全选
      直接回车 / none   不清理（取消）
  * 选择后会再次展示选中项的风险与损失，并询问 y/N 确认，输入 y 才会删除。
  * 删除完成后会自动重新扫描同一范围并输出“清理验证”：
      [通过] 选中的项已全部删除 + 当前范围内已无可清理项 = 清理干净
      [未通过] 仍有选中项残留时会列出残留项和大小
      [提示] 还有本次未选择的项时会列出并提示可再次清理
  * 选项 1/5 和 `scan` 只列出清单，不删除也不询问，不显示风险提示。
  * 清单中的路径显示为相对于当前扫描目录的相对路径（如
    `program\\AMA-Connect\\source\\target`）；Cargo 全局缓存显示为
    `~\\.cargo\\registry\\cache` 这类相对路径。实际删除仍使用完整路径。

风险与损失:
  * 删除不进入回收站，无法撤销。
  * 清理 target/：丢失全部增量编译缓存和已构建产物，下次构建需重新编译
    （可能从几秒到数十分钟）；不会删除源代码、Cargo.toml、Cargo.lock。
  * 清理全局缓存：丢失已下载的 crate 与 git 依赖，下次构建需联网重新下载/解压；
    离线或内网环境会构建失败。执行前请确认没有正在运行的 cargo 进程。
  * 所选目录及其所有子目录中的 Cargo 项目都会被扫描清理，请确认范围。
  * 只删除被识别为 Cargo 构建产物 / 缓存的目录；不跟随、不删除符号链接。
  * 删除前都会列出清单、展示风险与损失并询问确认（除非加 --yes）。"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_formatting() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1024), "1.0 KB");
        assert_eq!(format_size(2 * 1024 * 1024), "2.0 MB");
    }

    #[test]
    fn paths_are_normalized() {
        assert_eq!(normalize_path_arg("  \"C:\\foo bar\"  "), "C:\\foo bar");
        assert_eq!(normalize_path_arg("'C:\\x'"), "C:\\x");
        assert_eq!(normalize_path_arg("D:\\plain"), "D:\\plain");
        assert_eq!(normalize_path_arg("D:\\dir\\"), "D:\\dir");
        assert_eq!(normalize_path_arg("D:/dir/"), "D:/dir");
        assert_eq!(normalize_path_arg("C:\\"), "C:\\");
        assert_eq!(normalize_path_arg("D:\\dir\\\""), "D:\\dir");
    }

    #[test]
    fn selection_parsing() {
        assert_eq!(parse_selection("1 3", 5).unwrap(), vec![0, 2]);
        assert_eq!(parse_selection("1,3,5", 5).unwrap(), vec![0, 2, 4]);
        assert_eq!(parse_selection("1，3", 5).unwrap(), vec![0, 2]);
        assert_eq!(parse_selection("2-4", 5).unwrap(), vec![1, 2, 3]);
        assert_eq!(parse_selection("2-4 1", 5).unwrap(), vec![0, 1, 2, 3]);
        assert_eq!(parse_selection("3 3", 5).unwrap(), vec![2]);
        assert!(parse_selection("0", 5).is_err());
        assert!(parse_selection("6", 5).is_err());
        assert!(parse_selection("x", 5).is_err());
        assert!(parse_selection("4-2", 5).is_err());
        assert!(parse_selection("2-9", 5).is_err());
    }
}
