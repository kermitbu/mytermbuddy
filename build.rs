fn main() {
    // 反馈功能的内置 AtomGit 令牌：源码不保存明文，编译期注入到环境变量。
    // 优先级：构建环境变量 MYTERMBUDDY_ATOMGIT_TOKEN > 仓库根目录 .atomgit-token（已 gitignore）。
    println!("cargo:rerun-if-env-changed=MYTERMBUDDY_ATOMGIT_TOKEN");
    println!("cargo:rerun-if-changed=.atomgit-token");
    let from_env = std::env::var("MYTERMBUDDY_ATOMGIT_TOKEN")
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false);
    if !from_env {
        if let Ok(raw) = std::fs::read_to_string(".atomgit-token") {
            let token = raw.trim();
            if !token.is_empty() {
                println!("cargo:rustc-env=MYTERMBUDDY_ATOMGIT_TOKEN={token}");
            }
        }
    }
    tauri_build::build()
}
