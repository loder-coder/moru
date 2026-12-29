fn main() {
    // 여기 적은 명령도 capabilities/main.json 이 허락해야 화면이 부를 수 있다
    let app = tauri_build::AppManifest::new().commands(&["state", "choose", "run", "stop", "text", "press", "frame"]);
    // 사람의 답은 따로 둔다 (docs/ADR/0032). approval 의 명령은 모두 Windows 의 확인 창을 띄우기만 하고,
    // review 의 명령은 아무것도 허락하지 않는다
    let approval = tauri_build::InlinedPlugin::new().commands(&["ask"]);
    let review = tauri_build::InlinedPlugin::new().commands(&["refuse", "begin", "inspect", "artifact", "before", "picture", "compare", "hear", "hush", "still", "goto", "visit", "point", "note"]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(app).plugin("approval", approval).plugin("review", review)).unwrap();
}
