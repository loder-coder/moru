fn main() {
    // 여기 적은 명령도 capabilities/main.json 이 허락해야 화면이 부를 수 있다
    let app = tauri_build::AppManifest::new().commands(&["state", "choose", "run", "stop", "text", "press", "frame"]);
    // 사람의 답은 따로 둔다 (docs/ADR/0032). approval 의 명령은 모두 Windows 의 확인 창을 띄우기만 하고,
    // review 의 명령은 아무것도 허락하지 않는다
    let approval = tauri_build::InlinedPlugin::new().commands(&["ask"]);
    let review = tauri_build::InlinedPlugin::new().commands(&["refuse", "begin", "inspect", "artifact", "before", "picture", "compare", "hear", "hush", "still", "goto", "visit", "point", "note"]);
    // 작업을 적고 멈추고 보는 것. 맡기는 것은 approval 의 ask 가 확인 창을 지나서 한다
    let work = tauri_build::InlinedPlugin::new().commands(&["create", "tell", "cancel", "log", "look"]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(app).plugin("approval", approval).plugin("review", review).plugin("work", work)).unwrap();
}
