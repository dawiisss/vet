use std::fs;
use tempfile::tempdir;
use vet_core::{RgbColor, default_palette};
use vet_storage::{
    AppSettings, CursorPreference, ReloadOutcome, RendererPreference, SettingsStore, TabBarPosition,
};

#[test]
fn json5_comments_trailing_commas_and_unquoted_keys_parse() {
    let raw = r#"
    // Leading line comment
    {
      theme: 'nord',
      fontSize: 16,
      opacity: .85,
      renderer: "tiny-skia",
      cursorStyle: "bar",
      cursorBlink: false,
      maxActiveTerminals: 0x03,
      tabBarPosition: 'left',
      showStatusBar: true,
      /* Block comment */
      keybindings: {
        "ctrl+shift+p": "command-palette:toggle",
      },
    }
    "#;
    let parsed = AppSettings::from_json5_str(raw).unwrap();
    assert_eq!(parsed.theme, "nord");
    assert_eq!(parsed.font_size, 16.0);
    assert!((parsed.opacity - 0.85).abs() < 1e-4);
    assert_eq!(parsed.renderer, RendererPreference::TinySkia);
    assert_eq!(parsed.cursor_style, CursorPreference::Beam);
    assert!(!parsed.cursor_blink);
    assert_eq!(parsed.max_active_terminals, 3);
    assert_eq!(parsed.tab_bar_position, TabBarPosition::Left);
    assert_eq!(
        parsed.keybindings.get("ctrl+shift+p").map(String::as_str),
        Some("command-palette:toggle")
    );
}

#[test]
fn hot_reload_keeps_last_good_config_on_invalid_json5_and_recovers_when_repaired() {
    let dir = tempdir().unwrap();
    let cfg = dir.path().join("config.json5");
    fs::write(&cfg, "{ theme: 'dracula', fontSize: 17 }\n").unwrap();

    let mut store = SettingsStore::load_or_default(cfg.clone());
    assert_eq!(store.current().theme, "dracula");
    assert_eq!(store.current().font_size, 17.0);
    assert!(store.last_error().is_none());

    // External invalid edit -> last good config stays active!
    fs::write(&cfg, "{ theme: 'nord', broken: [1, 2, }\n").unwrap();
    let res = store.reload_if_changed();
    assert!(matches!(res, ReloadOutcome::Failed(_)));
    assert_eq!(store.current().theme, "dracula");
    assert_eq!(store.current().font_size, 17.0);
    assert!(store.last_error().is_some());

    // Atomic replacement with repaired valid JSON5 -> reloads cleanly!
    let tmp = dir.path().join("config.json5.atomic");
    fs::write(&tmp, "{ theme: 'github-light', fontSize: 14, }\n").unwrap();
    fs::rename(&tmp, &cfg).unwrap();
    let res2 = store.reload_if_changed();
    assert!(matches!(res2, ReloadOutcome::Updated(_)));
    assert_eq!(store.current().theme, "github-light");
    assert_eq!(store.current().font_size, 14.0);
    assert!(store.last_error().is_none());
}

#[test]
fn save_roundtrip_preserves_custom_themes_and_rejects_bad_hex() {
    let dir = tempdir().unwrap();
    let cfg = dir.path().join("config.json5");
    let mut store = SettingsStore::load_or_default(cfg.clone());

    let mut custom = default_palette();
    custom.accent = RgbColor::from_hex("#ff5500").unwrap();
    let mut next = store.current().clone();
    next.theme = "sunset".to_owned();
    next.custom_themes.insert("sunset".to_owned(), custom);
    store.save(&next).unwrap();

    // Own save should not double-trigger reload.
    assert_eq!(store.reload_if_changed(), ReloadOutcome::Unchanged);

    // Reloading in a fresh store recovers exact custom palette.
    let fresh = SettingsStore::load_or_default(cfg);
    assert_eq!(fresh.current().theme, "sunset");
    assert_eq!(fresh.current().active_palette(), custom);

    // Bad hex in customThemes fails validation cleanly.
    let bad = r#"{ customThemes: { broken: { background: "nope" } } }"#;
    assert!(AppSettings::from_json5_str(bad).is_err());
}
