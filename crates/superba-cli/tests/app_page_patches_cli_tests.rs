//! `spb app language [auto|zh-CN|en|app]` and `spb app features [on|off]`:
//! ChatGPT's language and its browser and Computer Use flags with an API key,
//! saved like the Settings → General rows.

mod common;

use std::sync::Arc;

use common::{FakeService, invoke_runtime, one_json, runtime};
use superba_core::AppLanguage;

async fn run(service: &Arc<FakeService>, args: &[&str]) -> (u8, String, String) {
    invoke_runtime(&runtime(service.clone()), args).await
}

fn settings(service: &Arc<FakeService>) -> superba_core::Settings {
    service.profiles.lock().unwrap().settings.clone()
}

#[tokio::test]
async fn the_language_is_shown_and_saved() {
    let service = FakeService::new();
    let (code, stdout, _) = run(&service, &["--locale", "en", "app", "language"]).await;
    assert_eq!(code, 0);
    assert!(
        stdout.contains("ChatGPT language with an API key: auto"),
        "{stdout}"
    );
    assert!(!service.calls().names.contains(&"save_settings"));
    for (value, want, line) in [
        (
            "zh-CN",
            AppLanguage::ZhCn,
            "API Key 下 ChatGPT 的界面语言：简体中文。",
        ),
        (
            "en",
            AppLanguage::En,
            "API Key 下 ChatGPT 的界面语言：English。",
        ),
        ("app", AppLanguage::App, "交给 ChatGPT 决定"),
        ("auto", AppLanguage::Auto, "自动"),
    ] {
        let (code, stdout, _) =
            run(&service, &["--locale", "zh-CN", "app", "language", value]).await;
        assert_eq!(code, 0, "{value}");
        assert_eq!(settings(&service).app_language, want, "{value}");
        assert!(stdout.contains(line), "{value}: {stdout}");
        assert!(
            stdout.contains("下次由 Superba 打开 ChatGPT 时生效"),
            "{stdout}"
        );
    }
    let (_, stdout, _) = run(&service, &["app", "language", "zh-CN", "--json"]).await;
    assert_eq!(one_json(&stdout)["app_language"], "zh-CN");
    // Anything else is refused before anything is saved.
    let before = settings(&service);
    let (code, _, _) = run(&service, &["app", "language", "ja"]).await;
    assert_ne!(code, 0);
    assert_eq!(settings(&service), before);
}

#[tokio::test]
async fn the_features_are_on_until_turned_off() {
    let service = FakeService::new();
    let (code, stdout, _) = run(&service, &["--locale", "en", "app", "features"]).await;
    assert_eq!(code, 0);
    assert!(
        stdout.contains("ChatGPT browser and Computer Use with an API key: on"),
        "{stdout}"
    );
    let (code, stdout, _) = run(&service, &["--locale", "en", "app", "features", "off"]).await;
    assert_eq!(code, 0);
    assert!(!settings(&service).app_features);
    assert!(stdout.contains(": off"), "{stdout}");
    assert!(
        stdout.contains("Takes effect the next time Superba opens ChatGPT"),
        "{stdout}"
    );
    let (_, stdout, _) = run(&service, &["app", "features", "on", "--json"]).await;
    assert_eq!(one_json(&stdout)["app_features"], true);
    assert!(settings(&service).app_features);
}
