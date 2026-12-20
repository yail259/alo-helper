fn main() {
    // config::bundled_server_url bakes this in (CI sets it from the repo's HELPER_SERVER_URL variable)
    println!("cargo:rerun-if-env-changed=ALO_SERVER_URL");
    tauri_build::build()
}
