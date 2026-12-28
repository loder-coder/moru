fn main() {
    // 여기 적은 명령도 capabilities/main.json 이 허락해야 화면이 부를 수 있다
    let app = tauri_build::AppManifest::new().commands(&["state", "choose", "run", "stop", "text", "press", "frame"]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(app)).unwrap();
}
