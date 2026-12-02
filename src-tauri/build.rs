fn main() {
    tauri_build::build();
    // 编译期注入的环境变量变化时强制重编（rust-cache 命中旧产物时，
    // option_env! 读到的还是旧 tag 版本，在线更新比对会永远落后）。
    println!("cargo:rerun-if-env-changed=AURORA_BUILD_VERSION");
    println!("cargo:rerun-if-env-changed=AURORA_REGION_LOCK");
}
