//! `moru new`: 견본 게임, AI용 안내, 승인을 막는 설정이 든 새 프로젝트.

use std::path::Path;

/// git 저장소도 새로 만들었으면 true
pub fn create(dir: &Path) -> Result<bool, String> {
    if dir.exists() && dir.read_dir().is_ok_and(|mut d| d.next().is_some()) {
        return Err(format!("{} 이(가) 비어 있지 않습니다", dir.display()));
    }
    let files = [
        ("src/game.moru", include_str!("../template/src/game.moru")),
        ("spec/spec.moru", include_str!("../template/spec/spec.moru")),
        ("AGENTS.md", include_str!("../template/AGENTS.md")),
        ("CLAUDE.md", include_str!("../template/CLAUDE.md")),
        (".gitignore", include_str!("../template/gitignore")),
        (".moru/agents/example-sprite/agent.json", include_str!("../template/.moru/agents/example-sprite/agent.json")),
        (".moru/agents/example-sprite/prompt.md", include_str!("../template/.moru/agents/example-sprite/prompt.md")),
        (".mcp.json", include_str!("../template/mcp.json")),
        (".claude/settings.json", include_str!("../template/.claude/settings.json")),
        (".claude/skills/moru/SKILL.md", include_str!("../skill/SKILL.md")),
        (".claude/skills/moru/LANGUAGE.md", include_str!("../docs/LANGUAGE.md")),
    ];
    for (f, text) in files {
        let path = dir.join(f);
        let done = std::fs::create_dir_all(path.parent().unwrap()).and_then(|_| std::fs::write(&path, text));
        done.map_err(|e| format!("{}: {e}", path.display()))?;
    }
    // 승인된 명세가 언제 어떻게 바뀌었는지 남도록 저장소로 시작한다. git이 없거나 이미 저장소 안이면 그대로 둔다
    let git = |args: &[&str]| std::process::Command::new("git").args(args).current_dir(dir).output().is_ok_and(|o| o.status.success());
    Ok(!git(&["rev-parse", "--is-inside-work-tree"]) && git(&["init", "-q"]))
}
