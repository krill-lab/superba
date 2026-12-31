#![allow(missing_docs)]
//! Preferences → Notifications (GH#12): the channels with their masked
//! secrets and the third-party mark, the test button reaching `notify_send`
//! (forced, one channel) and its result under the row, the add dialog's check
//! in the user's language, the palette entries and the hooks block.

mod router_harness;
mod support;

use std::sync::Arc;

use router_harness::Harness;
use superba_core::{ChannelKind, EventKind, Locale, NotifyChannel, Settings};
use superba_gui::pages::{Action, SuperbaSection, notify, superba};
use support::fake::{FakeOptions, FakeService};

fn settings() -> Settings {
    let mut s = Settings::default();
    s.notify.enabled = true;
    let mut tg = NotifyChannel::new("telegram-a1", ChannelKind::Telegram, "My phone");
    tg.params.insert("chat_id".into(), "518302047".into());
    tg.secret_hints
        .insert("bot_token".into(), "••••x9Qz".into());
    let mut wx = NotifyChannel::new("serverchan-b2", ChannelKind::ServerChan, "WeChat");
    wx.secret_hints.insert("send_key".into(), "••••okey".into());
    s.notify.channels = vec![tg, wx];
    s
}

#[test]
fn channels_test_button_and_hooks() {
    let service = Arc::new(FakeService::new(FakeOptions::default()));
    // Tall enough for the whole section below the scrolled-to title.
    let mut h = Harness::new([1280.0, 4800.0], Locale::ZhCn, service.clone(), false);
    let mut prefs = settings();
    let mut state = notify::State::default();
    // The palette's "Notifications" scrolls the section into view.
    h.frame(|_, cx, _| notify::command(&mut state, cx, "notify:show"));
    let f = h.until(
        |ui, cx, out| {
            superba::show(
                ui,
                cx,
                SuperbaSection::Notify,
                &mut superba::State::default(),
                &mut prefs,
                &mut state,
                &mut superba_gui::pages::superba::updates::State::default(),
                out,
            )
        },
        |f| f.has("My phone") && f.has("在 Codex 中信任"),
    );
    // The section scrolls into view with an animation: wait until the rows
    // stop moving, or the click below lands where the button used to be
    // (slower frames on Windows CI).
    let mut f = f;
    let mut settled = 0;
    for _ in 0..600 {
        let before = f.find("My phone");
        f = h.frame(|ui, cx, out| {
            superba::show(
                ui,
                cx,
                SuperbaSection::Notify,
                &mut superba::State::default(),
                &mut prefs,
                &mut state,
                &mut superba_gui::pages::superba::updates::State::default(),
                out,
            )
        });
        if before.is_some() && f.find("My phone") == before {
            settled += 1;
            if settled == 3 {
                break;
            }
        } else {
            settled = 0;
        }
    }
    assert_eq!(settled, 3, "the notifications section kept moving");
    for want in [
        "通知",
        "发送通知",
        "My phone",
        "WeChat",
        "第三方",
        "chat_id=518302047",
        "bot_token=••••x9Qz",
        "发送哪些事件",
        "回复开头和待批准的命令",
        "Codex：任务完成",
        "已安装",
        "在 Codex 中信任",
        "复制钩子配置",
    ] {
        assert!(f.has(want), "{want} missing:\n{}", f.all_text());
    }
    // No secret value is ever drawn, only the masked hints.
    assert!(!f.has("x9Qzx"));

    // The first channel's test button: one forced send to that channel. The
    // "测试" on the row of "My phone" (other sections, longer on Windows, can
    // draw a "测试" of their own above it).
    let phone = f.find("My phone").expect("the first channel's row");
    let test = f
        .texts
        .iter()
        .filter(|(t, _)| t == "测试")
        .map(|(_, r)| *r)
        .min_by(|a, b| {
            let da = (a.center().y - phone.center().y).abs();
            let db = (b.center().y - phone.center().y).abs();
            da.total_cmp(&db)
        })
        .expect("a test button");
    h.click_at(test.center());
    let f = h.until(
        |ui, cx, out| {
            superba::show(
                ui,
                cx,
                SuperbaSection::Notify,
                &mut superba::State::default(),
                &mut prefs,
                &mut state,
                &mut superba_gui::pages::superba::updates::State::default(),
                out,
            )
        },
        |f| f.has("已送达（12 毫秒）"),
    );
    let sends = service.notify_sends();
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].0.kind, EventKind::Test);
    assert!(sends[0].1.force);
    assert_eq!(sends[0].1.channel.as_deref(), Some("telegram-a1"));
    assert!(f.actions.iter().any(|a| matches!(a, Action::Toast { .. })));
}

#[test]
fn gemini_source_can_be_muted_and_its_hook_entries_copied() {
    let service = Arc::new(FakeService::new(FakeOptions::default()));
    for (width, locale, copy) in [
        (960.0, Locale::En, "Copy hook entries"),
        (960.0, Locale::ZhCn, "复制钩子配置"),
        (1280.0, Locale::ZhCn, "复制钩子配置"),
    ] {
        let mut h = Harness::new([width, 4200.0], locale, service.clone(), false);
        let mut prefs = settings();
        let mut state = notify::State::default();
        let mut show =
            |ui: &mut egui::Ui, cx: &superba_gui::pages::Cx<'_>, out: &mut Vec<Action>| {
                notify::body_ui(ui, cx, &mut prefs, &mut state, out);
            };
        let f = h.until(&mut show, |f| {
            f.texts.iter().filter(|(t, _)| t == copy).count() == 2
        });
        let labels: Vec<_> = f
            .clipped_texts
            .iter()
            .filter(|(t, _, _)| t == "Gemini CLI")
            .collect();
        assert_eq!(labels.len(), 2, "source toggle and hooks row");
        assert!(f.has("~/.gemini/settings.json"));
        for (_, rect, clip) in &labels {
            assert!(
                clip.expand(1.0).contains_rect(*rect),
                "{rect:?} clipped by {clip:?}"
            );
        }
        let button = f.texts.iter().rev().find(|(t, _)| t == copy).unwrap().1;
        h.click_at(button.center());
        let result = h.frames(3, &mut show);
        let copied = result
            .actions
            .iter()
            .find_map(|a| match a {
                Action::Copy(text) => serde_json::from_str::<serde_json::Value>(text).ok(),
                _ => None,
            })
            .expect("Gemini hook JSON");
        assert!(copied["hooks"]["AfterAgent"].is_array());
        assert!(copied["hooks"]["Notification"].is_array());
        assert!(copied["hooks"].get("Stop").is_none());

        // The switch sits just left of its label in the right-to-left controls.
        h.click_at(labels[0].1.left_center() - egui::vec2(22.0, 0.0));
        h.frames(3, &mut show);
        assert!(prefs.notify.triggers.muted_harnesses.contains("gemini"));
        assert_eq!(prefs.notify.triggers.muted_harnesses.len(), 1);
    }
}

#[test]
fn the_add_dialog_checks_fields_in_the_users_language() {
    let service = Arc::new(FakeService::new(FakeOptions::default()));
    let mut h = Harness::new([1280.0, 900.0], Locale::ZhCn, service.clone(), false);
    let mut prefs = settings();
    let mut state = notify::State::default();
    h.frame(|_, cx, _| notify::command(&mut state, cx, "notify:add"));
    assert!(state.editor().is_some());
    let f = h.until(
        |ui, cx, out| {
            superba::show(
                ui,
                cx,
                SuperbaSection::Notify,
                &mut superba::State::default(),
                &mut prefs,
                &mut state,
                &mut superba_gui::pages::superba::updates::State::default(),
                out,
            )
        },
        |f| f.has("添加通知渠道"),
    );
    assert!(f.has("机器人 Token") && f.has("Chat ID") && f.has("@BotFather"));
    h.click_text(&f, "保存");
    let f = h.until(
        |ui, cx, out| {
            superba::show(
                ui,
                cx,
                SuperbaSection::Notify,
                &mut superba::State::default(),
                &mut prefs,
                &mut state,
                &mut superba_gui::pages::superba::updates::State::default(),
                out,
            )
        },
        |f| f.has("请填写机器人 Token"),
    );
    assert!(f.has("添加通知渠道"), "the dialog stays open");
    assert!(service.notify_saves().is_empty(), "nothing saved");
}

#[test]
fn adding_a_kind_by_command_opens_its_form() {
    let service = Arc::new(FakeService::new(FakeOptions::default()));
    let mut h = Harness::new([1280.0, 900.0], Locale::ZhCn, service, false);
    let mut prefs = settings();
    let mut state = notify::State::default();
    h.frame(|_, cx, _| notify::command(&mut state, cx, "notify:add:serverchan"));
    assert_eq!(
        state.editor().map(|e| e.kind),
        Some(ChannelKind::ServerChan)
    );
    let f = h.until(
        |ui, cx, out| {
            superba::show(
                ui,
                cx,
                SuperbaSection::Notify,
                &mut superba::State::default(),
                &mut prefs,
                &mut state,
                &mut superba_gui::pages::superba::updates::State::default(),
                out,
            )
        },
        |f| f.has("SendKey"),
    );
    // Said plainly: the message goes through a third party.
    assert!(f.has("第三方服务"), "{}", f.all_text());
    assert!(f.has("个人微信没有官方机器人接口"));
}
