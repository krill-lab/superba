//! `spb usage`: the request log without a subcommand, `log` and `stats`, rows
//! from Codex's session files marked as such; the router's log and stats
//! subcommands are gone.

mod common;

use common::*;
use superba_core::*;

#[tokio::test]
async fn usage_keeps_tool_filters_separate_from_record_sources() {
    let service = FakeService::new();
    let (code, _, stderr) = invoke(
        service.clone(),
        &[
            "usage",
            "--tool",
            "codex,gemini",
            "--tool",
            "opencode",
            "--source",
            "router",
        ],
    )
    .await;
    assert_eq!(code, 0, "{stderr}");
    let q = service.v3.lock().unwrap().queries[0].clone();
    assert_eq!(
        q.harnesses,
        [
            RequestHarness::Codex,
            RequestHarness::Gemini,
            RequestHarness::OpenCode
        ]
    );
    assert_eq!(q.source, Some(RequestSource::Router));
    let (code, _, stderr) = invoke(
        service.clone(),
        &["usage", "log", "--source", "claude-code"],
    )
    .await;
    assert_eq!(code, 0, "{stderr}");
    let q = service.v3.lock().unwrap().queries[1].clone();
    assert!(q.harnesses.is_empty());
    assert_eq!(q.source, Some(RequestSource::ClaudeTranscript));

    use clap::Parser;
    assert!(superba_cli::Cli::try_parse_from(["spb", "usage", "log", "--tool", "typo"]).is_err());
}

#[tokio::test]
async fn mixed_log_labels_each_tool_and_never_uses_a_codex_title_for_another_tool() {
    let service = FakeService::new();
    {
        let mut v3 = service.v3.lock().unwrap();
        let mut other = v3.page.rows[0].clone();
        other.id = 2;
        other.harness = RequestHarness::ClaudeCode;
        // Even a matching cache key must not give this row a Codex title.
        other.session_id = Some("claude-session".into());
        v3.page.rows.push(other);
    }
    let (code, stdout, stderr) = invoke(service.clone(), &["usage", "log"]).await;
    assert_eq!(code, 0, "{stderr}");
    let claude = stdout
        .lines()
        .find(|line| line.contains("Claude Code"))
        .expect("tool label");
    assert!(claude.contains("claude-s"), "{claude}");
    assert_eq!(stdout.matches("Refactor the parser").count(), 1);
    let (_, json, _) = invoke(service.clone(), &["usage", "log", "--json"]).await;
    assert_eq!(
        one_json(&json),
        serde_json::to_value(&service.v3.lock().unwrap().page).unwrap()
    );
}

#[tokio::test]
async fn stats_render_tool_scoped_keys_only_for_people() {
    let service = FakeService::new();
    for (by, grouping, key, label) in [
        ("tool", StatsGroupBy::Harness, "claude-code", "Claude Code"),
        (
            "tool-model",
            StatsGroupBy::HarnessModel,
            "claude-code\u{1f}model-a",
            "Claude Code · model-a",
        ),
        (
            "session",
            StatsGroupBy::Session,
            "claude-code\u{1f}thread-a",
            "Claude Code · thread-a",
        ),
    ] {
        service.v3.lock().unwrap().stats.buckets = vec![StatsBucket {
            key: key.into(),
            label: key.into(),
            totals: RequestTotals::default(),
            lines: vec![],
        }];
        let args = [
            "usage",
            "stats",
            "--tool",
            "claude-code",
            "--source",
            "claude-code",
            "--by",
            by,
        ];
        let (code, stdout, stderr) = invoke(service.clone(), &args).await;
        assert_eq!(code, 0, "{stderr}");
        let q = service
            .v3
            .lock()
            .unwrap()
            .stats_queries
            .last()
            .unwrap()
            .clone();
        assert_eq!(q.by, grouping);
        assert_eq!(q.harnesses, [RequestHarness::ClaudeCode]);
        assert_eq!(q.source, Some(RequestSource::ClaudeTranscript));
        assert!(
            stdout.contains(label) && !stdout.contains('\u{1f}'),
            "{stdout}"
        );
        let (_, json, _) = invoke(service.clone(), &["usage", "stats", "--by", by, "--json"]).await;
        assert_eq!(one_json(&json)["buckets"][0]["key"], key);
    }
}

#[tokio::test]
async fn usage_lists_the_log_without_a_subcommand_and_marks_session_file_rows() {
    let service = FakeService::new();
    {
        let mut v3 = service.v3.lock().unwrap();
        let mut rollout = v3.page.rows[0].clone();
        rollout.id = -7;
        rollout.source = RequestSource::Rollout;
        rollout.line_id = None;
        rollout.line_name = None;
        rollout.first_token_ms = None;
        rollout.tps_milli = None;
        v3.page.rows.push(rollout);
    }
    let (code, stdout, stderr) = invoke(service.clone(), &["usage", "--since", "3h"]).await;
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("Source"), "{stdout}");
    assert!(stdout.contains("router"), "{stdout}");
    assert!(stdout.contains("session file"), "{stdout}");
    let q = service.v3.lock().unwrap().queries[0].clone();
    assert!(q.from.is_some());
    let (code, stdout, _) = invoke(service.clone(), &["--locale", "zh-CN", "usage", "log"]).await;
    assert_eq!(code, 0);
    assert!(stdout.contains("来源"), "{stdout}");
    assert!(stdout.contains("会话记录"), "{stdout}");
    let (code, _, _) = invoke(service.clone(), &["usage", "stats", "--by", "day"]).await;
    assert_eq!(code, 0);
    assert_eq!(
        service.v3.lock().unwrap().stats_queries[0].by,
        StatsGroupBy::Day
    );
    use clap::Parser;
    for gone in [["spb", "router", "log"], ["spb", "router", "stats"]] {
        assert!(superba_cli::Cli::try_parse_from(gone).is_err(), "{gone:?}");
    }
}
