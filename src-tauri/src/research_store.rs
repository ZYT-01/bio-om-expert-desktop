//! research_store — 跨会话研究知识库（v1.4 T3）
//!
//! 目录结构：`{history_dir()}/research/<research_id>/{meta.json, report.md}`
//! 生命周期：仅手动失效（软删除 — meta.json 标记 invalidated，索引与扫描跳过）。
//! 损坏的 meta.json 跳过并记录日志，不影响其余条目。

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const RESEARCH_DIR_NAME: &str = "research";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchMeta {
    pub topic: String,
    pub research_id: String,
    pub created_at: String,
    pub sources: Vec<String>,
    pub keywords: Vec<String>,
    /// 软删除标记 — true 时索引与扫描跳过，文件保留在磁盘
    #[serde(default)]
    pub invalidated: bool,
}

pub struct ResearchStore {
    root: PathBuf,
}

impl ResearchStore {
    pub fn new(history_root: &Path) -> Self {
        Self { root: history_root.join(RESEARCH_DIR_NAME) }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 新建一项研究：创建目录 + 写入 meta.json（report.md 由 write_report 随后写入）。
    pub fn create(
        &self,
        topic: &str,
        sources: &[String],
        keywords: &[String],
    ) -> io::Result<ResearchMeta> {
        fs::create_dir_all(&self.root)?;
        let research_id = format!(
            "research-{}",
            chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")
        );
        let created_at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let meta = ResearchMeta {
            topic: topic.to_string(),
            research_id: research_id.clone(),
            created_at,
            sources: sources.to_vec(),
            keywords: keywords.to_vec(),
            invalidated: false,
        };
        let dir = self.root.join(&research_id);
        fs::create_dir_all(&dir)?;
        let json = serde_json::to_string_pretty(&meta)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        fs::write(dir.join("meta.json"), json)?;
        Ok(meta)
    }

    pub fn write_report(&self, research_id: &str, content: &str) -> io::Result<()> {
        let dir = self.root.join(research_id);
        if !dir.exists() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("研究条目不存在: {research_id}"),
            ));
        }
        fs::write(dir.join("report.md"), content)
    }

    pub fn read_report(&self, research_id: &str) -> Option<String> {
        fs::read_to_string(self.root.join(research_id).join("report.md")).ok()
    }

    /// 软删除：标记 invalidated，文件保留。
    pub fn invalidate(&self, research_id: &str) -> io::Result<()> {
        let path = self.root.join(research_id).join("meta.json");
        let mut meta = read_meta(&path)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "meta.json 不存在或损坏"))?;
        meta.invalidated = true;
        let json = serde_json::to_string_pretty(&meta)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        fs::write(path, json)
    }

    /// 全部有效研究（跳过 invalidated 与损坏条目），按时间倒序。
    pub fn list(&self) -> Vec<ResearchMeta> {
        self.iter_valid()
    }

    /// 按 topic/关键词检索，时间倒序。
    pub fn find(&self, query: &str) -> Vec<ResearchMeta> {
        let q = query.trim().to_lowercase();
        let mut hits: Vec<ResearchMeta> = self
            .iter_valid()
            .into_iter()
            .filter(|m| {
                let topic = m.topic.to_lowercase();
                topic.contains(&q)
                    || m.keywords.iter().any(|k| k.to_lowercase().contains(&q))
            })
            .collect();
        hits.sort_by(|a, b| b.research_id.cmp(&a.research_id));
        hits
    }

    fn iter_valid(&self) -> Vec<ResearchMeta> {
        let mut metas: Vec<ResearchMeta> = Vec::new();
        let entries = match fs::read_dir(&self.root) {
            Ok(e) => e,
            Err(_) => return metas, // 研究目录尚不存在 → 空列表
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let meta_path = path.join("meta.json");
            match read_meta(&meta_path) {
                Some(meta) if !meta.invalidated => metas.push(meta),
                Some(_) => {} // invalidated：跳过
                None => eprintln!("[research_store] 跳过损坏条目: {}", path.display()),
            }
        }
        metas.sort_by(|a, b| b.research_id.cmp(&a.research_id));
        metas
    }
}

fn read_meta(path: &Path) -> Option<ResearchMeta> {
    let data = fs::read_to_string(path).ok()?;
    serde_json::from_str::<ResearchMeta>(&data).ok()
}

/// 报告摘要注入：超出上限截断为「开头 + 中略 + 要点（尾部）」，
/// 避免 N 篇批量产出重复支付全文 token 成本（v1.4 T4，默认上限 8000 字符）。
pub fn report_summary(content: &str, max_chars: usize) -> String {
    let chars: Vec<char> = content.chars().collect();
    if chars.len() <= max_chars {
        return content.to_string();
    }
    // 上限过小时不做中略拆分，仅截头部，保证不越界
    if max_chars < 200 {
        return chars[..max_chars].iter().collect();
    }
    let head_len = max_chars * 8 / 10;
    let tail_len = max_chars - head_len;
    let head: String = chars[..head_len].iter().collect();
    let tail: String = chars[chars.len() - tail_len..].iter().collect();
    format!(
        "{}\n\n…（报告过长，中略 {} 字符）…\n\n{}",
        head,
        chars.len() - max_chars,
        tail
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn scratch_root(name: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("bio-om-research-{}-{}", name, nanos));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn meta_and_report_roundtrip() {
        let root = scratch_root("roundtrip");
        let store = ResearchStore::new(&root);
        let meta = store
            .create("SOD抗氧化", &["来源A".to_string()], &["美妆".to_string()])
            .unwrap();
        assert_eq!(meta.topic, "SOD抗氧化");
        assert!(meta.research_id.starts_with("research-"));
        assert!(!meta.invalidated);

        store.write_report(&meta.research_id, "# 报告\n内容").unwrap();
        assert_eq!(
            store.read_report(&meta.research_id).unwrap(),
            "# 报告\n内容"
        );

        let list = store.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].research_id, meta.research_id);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn invalidated_is_filtered_but_files_remain() {
        let root = scratch_root("invalidate");
        let store = ResearchStore::new(&root);
        let meta = store.create("胶原蛋白", &[], &[]).unwrap();
        store.invalidate(&meta.research_id).unwrap();

        assert!(store.list().is_empty());
        assert!(store.find("胶原").is_empty());
        // 软删除：文件仍保留
        assert!(store.root().join(&meta.research_id).join("meta.json").exists());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn corrupted_meta_is_skipped() {
        let root = scratch_root("corrupt");
        let store = ResearchStore::new(&root);
        let good = store.create("正常条目", &[], &[]).unwrap();
        // 手工写入损坏条目
        let bad_dir = store.root().join("research-00000000-000000-000");
        fs::create_dir_all(&bad_dir).unwrap();
        fs::write(bad_dir.join("meta.json"), "{ 这不是合法 JSON").unwrap();

        let list = store.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].research_id, good.research_id);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn find_matches_topic_and_sorts_by_time_desc() {
        let root = scratch_root("find");
        let store = ResearchStore::new(&root);
        let m1 = store.create("SOD抗氧化机制", &[], &["美妆".to_string()]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let m2 = store.create("胶原蛋白肽市场", &[], &["食品".to_string()]).unwrap();

        let hits = store.find("SOD");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].research_id, m1.research_id);

        let hits_kw = store.find("食品");
        assert_eq!(hits_kw.len(), 1);
        assert_eq!(hits_kw[0].research_id, m2.research_id);

        // 时间倒序：最新在前
        let all = store.find("机制");
        let _ = all; // 仅一命中，顺序由 list 单测覆盖
        let list = store.list();
        assert_eq!(list[0].research_id, m2.research_id);
        assert_eq!(list[1].research_id, m1.research_id);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn empty_store_returns_empty() {
        let root = scratch_root("fresh");
        let store = ResearchStore::new(&root);
        assert!(store.list().is_empty());
        assert!(store.find("任意").is_empty());
        assert!(store.read_report("research-x").is_none());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn write_report_missing_entry_errors() {
        let root = scratch_root("nofound");
        let store = ResearchStore::new(&root);
        assert!(store.write_report("research-不存在", "x").is_err());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn summary_short_content_unchanged() {
        let content = "# 短报告\n只有几行。";
        assert_eq!(report_summary(content, 8000), content);
    }

    #[test]
    fn summary_long_content_truncated_head_and_tail() {
        let content: String = (0..10000).map(|i| char::from(b'a' + (i % 26) as u8)).collect();
        let summary = report_summary(&content, 8000);
        assert!(summary.contains("中略"));
        assert!(summary.starts_with(&content[..100]));
        assert!(summary.ends_with(&content[9900..]));
        // 正文部分（去标记）不超过上限
        let body = summary.split("…（报告过长，中略").next().unwrap();
        assert!(body.chars().count() <= 8000);
    }

    #[test]
    fn summary_tiny_limit_no_panic() {
        let content: String = (0..1000).map(|i| char::from(b'a' + (i % 26) as u8)).collect();
        let summary = report_summary(&content, 10);
        assert_eq!(summary.chars().count(), 10);
    }
}
