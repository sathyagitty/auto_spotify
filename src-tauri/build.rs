fn main() {
    println!("cargo:rerun-if-env-changed=SPOTIFY_CLIENT_ID");
    tauri_build::build()
}
