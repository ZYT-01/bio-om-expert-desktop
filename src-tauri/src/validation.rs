//! 输出文件校验 — 9 文件契约（与 rename_to_chinese 映射保持一致）
//!
//! T2: 不再以退出码为唯一成功标准。claude -p 空输出同样返回 0，
//! 之前会假成功；现在按执行过的步骤校验产出文件是否齐全。
//! 单篇与批量共用此判定函数（v1.4）。

use std::path::PathBuf;

use crate::ExecutionStep;

/// content-writing 的产出文件（research_report.md 由研究步骤产出，此处共 8 个）
const CONTENT_FILES: [&str; 8] = [
    "article_draft.md",
    "article_interaction.md",
    "video_script.md",
    "voiceover.md",
    "article_engage.md",
    "image_suggestions.md",
    "article_headlines.md",
    "script_scenes.md",
];

/// 研究类 skill 的产出文件
const RESEARCH_FILES: [&str; 1] = ["research_report.md"];

/// 校验执行过的步骤是否产出了契约要求的文件。
/// 返回缺失文件列表；空列表 = 全部齐备。
pub fn validate_output_files(dir: &str, steps: &[ExecutionStep]) -> Vec<String> {
    let mut expected: Vec<&str> = Vec::new();
    for step in steps {
        match step.skill.as_str() {
            "web-research" | "url-research" | "local-research" | "report-generator" => {
                expected.extend_from_slice(&RESEARCH_FILES);
            }
            "content-writing" => expected.extend_from_slice(&CONTENT_FILES),
            // 未知 skill 不设期望，避免误判失败
            _ => {}
        }
    }
    let mut missing: Vec<String> = expected
        .iter()
        .filter(|f| !PathBuf::from(dir).join(f).exists())
        .map(|f| f.to_string())
        .collect();
    missing.sort();
    missing.dedup();
    missing
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn step(skill: &str) -> ExecutionStep {
        ExecutionStep {
            skill: skill.to_string(),
            display: String::new(),
            description: String::new(),
            produces: String::new(),
            prompt: String::new(),
        }
    }

    fn scratch_dir(name: &str) -> String {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("bio-om-validate-{}-{}", name, nanos));
        fs::create_dir_all(&dir).unwrap();
        dir.to_string_lossy().to_string()
    }

    fn touch(dir: &str, file: &str) {
        fs::write(PathBuf::from(dir).join(file), "x").unwrap();
    }

    const FULL_CHAIN: [&str; 3] = ["web-research", "report-generator", "content-writing"];
    const ALL_NINE: [&str; 9] = [
        "research_report.md",
        "article_draft.md",
        "article_interaction.md",
        "video_script.md",
        "voiceover.md",
        "article_engage.md",
        "image_suggestions.md",
        "article_headlines.md",
        "script_scenes.md",
    ];

    #[test]
    fn full_chain_all_files_present_returns_empty() {
        let dir = scratch_dir("full-ok");
        for f in &ALL_NINE {
            touch(&dir, f);
        }
        let steps: Vec<ExecutionStep> = FULL_CHAIN.iter().map(|s| step(s)).collect();
        assert!(validate_output_files(&dir, &steps).is_empty());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn missing_single_content_file_is_reported() {
        let dir = scratch_dir("missing-one");
        for f in &ALL_NINE[..8] {
            touch(&dir, f);
        }
        let steps: Vec<ExecutionStep> = FULL_CHAIN.iter().map(|s| step(s)).collect();
        assert_eq!(validate_output_files(&dir, &steps), vec!["script_scenes.md"]);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn empty_dir_reports_all_nine() {
        let dir = scratch_dir("empty");
        let steps: Vec<ExecutionStep> = FULL_CHAIN.iter().map(|s| step(s)).collect();
        let missing = validate_output_files(&dir, &steps);
        assert_eq!(missing.len(), 9);
        assert!(missing.contains(&"research_report.md".to_string()));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn research_only_requires_only_report() {
        let dir = scratch_dir("research-only");
        touch(&dir, "research_report.md");
        let steps = vec![step("web-research")];
        assert!(validate_output_files(&dir, &steps).is_empty());

        let steps2 = vec![step("web-research"), step("report-generator")];
        assert!(validate_output_files(&dir, &steps2).is_empty());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn research_only_missing_report_is_reported() {
        let dir = scratch_dir("research-missing");
        let steps = vec![step("url-research")];
        assert_eq!(validate_output_files(&dir, &steps), vec!["research_report.md"]);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn unknown_skill_expects_nothing() {
        let dir = scratch_dir("unknown");
        let steps = vec![step("some-future-skill")];
        assert!(validate_output_files(&dir, &steps).is_empty());
        fs::remove_dir_all(&dir).ok();
    }
}
