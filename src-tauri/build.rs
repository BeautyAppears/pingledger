fn main() {
    // 前端产物变化时重新执行构建脚本，让 tauri-build 把新的 dist 拷进 OUT_DIR；
    // 否则 cargo 只增量重编 crate，会继续嵌入上一次的资源。
    println!("cargo:rerun-if-changed=../dist");
    tauri_build::build()
}
