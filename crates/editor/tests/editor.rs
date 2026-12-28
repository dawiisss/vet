use std::fs;
use tempfile::tempdir;
use vet_editor::{
    Document, EditorError, Language, LineEnding, MAX_FILE_BYTES, TokenKind, highlight_line,
    write_save,
};

#[test]
fn open_edit_undo_redo_and_preserve_line_endings() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("notes.rs");
    fs::write(&path, "fn main() {\r\n    println!(\"hi\");\r\n}\r\n").unwrap();

    let mut doc = Document::open(&path).unwrap();
    assert_eq!(doc.language(), Language::Rust);
    assert_eq!(doc.line_ending(), LineEnding::CrLf);
    assert!(!doc.is_dirty());

    doc.insert_text("// Pending edit\n");
    assert!(doc.is_dirty());
    assert!(doc.to_text().starts_with("// Pending edit\nfn main()"));

    assert!(doc.undo());
    assert!(!doc.is_dirty());
    assert!(doc.to_text().starts_with("fn main()"));

    assert!(doc.redo());
    assert!(doc.is_dirty());

    let payload = doc.prepare_save().unwrap();
    let (rev, order) = write_save(&payload).unwrap();
    assert!(doc.complete_save(rev, order));
    assert!(!doc.is_dirty());

    let on_disk = fs::read_to_string(&path).unwrap();
    assert_eq!(
        on_disk,
        "// Pending edit\r\nfn main() {\r\n    println!(\"hi\");\r\n}\r\n"
    );
}

#[test]
fn older_save_cannot_clear_newer_edits() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("sample.txt");
    fs::write(&path, "v1\n").unwrap();

    let mut doc = Document::open(&path).unwrap();
    doc.move_doc_end(false);
    doc.insert_text("v2");
    let first_save = doc.prepare_save().unwrap();

    // User types while first save is still in flight.
    doc.insert_text("v3");
    let second_save = doc.prepare_save().unwrap();

    // First save finishes -> newer edit keeps document dirty.
    let (rev1, ord1) = write_save(&first_save).unwrap();
    assert!(doc.complete_save(rev1, ord1));
    assert!(doc.is_dirty());

    // Second save finishes -> document is now clean.
    let (rev2, ord2) = write_save(&second_save).unwrap();
    assert!(doc.complete_save(rev2, ord2));
    assert!(!doc.is_dirty());

    // Stale out-of-order completion cannot regress saved_revision.
    assert!(!doc.complete_save(rev1, ord1));
    assert!(!doc.is_dirty());
}

#[test]
fn failed_reads_reject_oversized_binary_and_missing_files() {
    let dir = tempdir().unwrap();

    let missing = dir.path().join("does-not-exist.rs");
    assert!(matches!(
        Document::open(&missing),
        Err(EditorError::Io { .. })
    ));

    let binary = dir.path().join("blob.bin");
    fs::write(&binary, [0xff, 0x00, 0xfe, 0x01]).unwrap();
    assert!(matches!(
        Document::open(&binary),
        Err(EditorError::InvalidUtf8 { .. })
    ));

    let big = dir.path().join("big.txt");
    let file = fs::File::create(&big).unwrap();
    file.set_len(MAX_FILE_BYTES + 1).unwrap();
    assert!(matches!(
        Document::open(&big),
        Err(EditorError::TooLarge { .. })
    ));

    assert!(matches!(
        Document::open(dir.path()),
        Err(EditorError::IsDirectory { .. })
    ));
}

#[test]
fn readonly_save_fails_without_clearing_dirty_state() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("locked.txt");
    fs::write(&path, "original\n").unwrap();
    let mut perms = fs::metadata(&path).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&path, perms).unwrap();

    let mut doc = Document::open(&path).unwrap();
    doc.insert_text("edited ");
    assert!(doc.is_dirty());
    let payload = doc.prepare_save().unwrap();
    assert!(write_save(&payload).is_err());
    assert!(doc.is_dirty());

    // Restore write permission so tempdir cleans up reliably.
    let mut restore = fs::metadata(&path).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    restore.set_readonly(false);
    fs::set_permissions(&path, restore).unwrap();
}

#[test]
fn grapheme_cursor_selection_and_find() {
    let mut doc = Document::from_text(None, "A界e\u{301}👨‍👩‍👧‍👦!\nsecond line", true);
    doc.move_right(false);
    doc.move_right(true); // select "界"
    doc.move_right(true); // select "e\u{301}"
    doc.move_right(true); // select family emoji
    assert_eq!(doc.selected_text().as_deref(), Some("界e\u{301}👨‍👩‍👧‍👦"));

    doc.backspace();
    assert_eq!(doc.line(0), Some("A!"));
    assert!(doc.undo());
    assert_eq!(doc.line(0), Some("A界e\u{301}👨‍👩‍👧‍👦!"));

    assert!(doc.find("SECOND", false));
    assert_eq!(doc.selected_text().as_deref(), Some("second"));
}

#[test]
fn syntax_highlighting_identifies_rust_tokens() {
    let line = "pub fn demo(n: usize) -> String { \"ok\" } // note";
    let tokens = highlight_line(Language::Rust, line);
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Keyword && &line[t.range.clone()] == "pub")
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Type && &line[t.range.clone()] == "String")
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::String && &line[t.range.clone()] == "\"ok\"")
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == TokenKind::Comment && &line[t.range.clone()] == "// note")
    );
}

#[test]
fn language_detection_covers_fifty_plus_types_and_bounds_long_lines() {
    use std::path::Path;
    let samples = [
        ("main.rs", Language::Rust),
        ("app.tsx", Language::TypeScript),
        ("index.mjs", Language::JavaScript),
        ("train.py", Language::Python),
        ("server.go", Language::Go),
        ("kernel.c", Language::C),
        ("engine.cpp", Language::Cpp),
        ("Program.cs", Language::CSharp),
        ("Main.java", Language::Java),
        ("App.kt", Language::Kotlin),
        ("View.swift", Language::Swift),
        ("Rakefile.rb", Language::Ruby),
        ("index.php", Language::Php),
        ("init.lua", Language::Lua),
        ("build.zig", Language::Zig),
        ("mix.exs", Language::Elixir),
        ("Main.hs", Language::Haskell),
        ("parser.ml", Language::Ocaml),
        ("App.scala", Language::Scala),
        ("main.dart", Language::Dart),
        ("plot.r", Language::R),
        ("script.pl", Language::Perl),
        ("run.fish", Language::Shell),
        ("deploy.ps1", Language::PowerShell),
        ("schema.sql", Language::Sql),
        ("index.html", Language::Html),
        ("icon.svg", Language::Xml),
        ("style.css", Language::Css),
        ("theme.scss", Language::Scss),
        ("config.json5", Language::Json),
        ("compose.yaml", Language::Yaml),
        ("Cargo.toml", Language::Toml),
        (".env", Language::Ini),
        ("README.md", Language::Markdown),
        ("Dockerfile", Language::Dockerfile),
        ("Makefile", Language::Makefile),
        ("flake.nix", Language::Nix),
        ("main.tf", Language::Hcl),
        ("api.graphql", Language::Graphql),
        ("rpc.proto", Language::Protobuf),
        ("schema.prisma", Language::Prisma),
        ("App.svelte", Language::Svelte),
        ("App.vue", Language::Vue),
        ("paper.tex", Language::Latex),
        ("fix.patch", Language::Diff),
        ("boot.asm", Language::Assembly),
        ("CMakeLists.txt", Language::Cmake),
        ("meson.build", Language::Meson),
        ("Jenkinsfile", Language::Groovy),
        ("core.clj", Language::Clojure),
        ("node.erl", Language::Erlang),
        ("unknown.xyz", Language::Plain),
    ];
    assert!(samples.len() >= 50);
    for (name, expected) in samples {
        assert_eq!(Language::from_path(Path::new(name)), expected, "{name}");
    }

    // Long 32 KiB line must not panic or hang; falls back cleanly to a single Plain token.
    let huge = "a".repeat(32 * 1024);
    let toks = highlight_line(Language::Rust, &huge);
    assert_eq!(toks.len(), 1);
    assert_eq!(toks[0].kind, TokenKind::Plain);
}

#[test]
fn find_replace_and_tab_completion_work_and_undo_cleanly() {
    use std::path::PathBuf;
    let mut doc = Document::from_text(
        Some(PathBuf::from("demo.rs")),
        "let configuration_value = 1;\nlet x = conf",
        true,
    );
    doc.move_doc_end(false);
    // Inline completion suggests the remainder of `configuration_value`.
    assert_eq!(doc.completion_suffix().as_deref(), Some("iguration_value"));
    assert!(doc.accept_completion());
    assert_eq!(doc.line(1), Some("let x = configuration_value"));
    // No completion immediately after full identifier -> Tab falls back to indentation.
    assert!(!doc.accept_completion());

    // Replace all in one undoable transaction.
    let replaced = doc.replace_all("configuration_value", "cfg_val");
    assert_eq!(replaced, 2);
    assert_eq!(doc.to_text(), "let cfg_val = 1;\nlet x = cfg_val");
    assert!(doc.undo());
    assert_eq!(
        doc.to_text(),
        "let configuration_value = 1;\nlet x = configuration_value"
    );

    // Replace single match.
    doc.move_doc_start(false);
    assert!(doc.replace_next("configuration_value", "first_val"));
    assert_eq!(
        doc.to_text(),
        "let first_val = 1;\nlet x = configuration_value"
    );
}

#[test]
fn goto_line_matching_brackets_and_multi_cursor_edit_undo_cleanly() {
    use vet_editor::Position;
    let mut doc = Document::from_text(
        None,
        "fn main() {\n    let foo = (1 + (2 * 3));\n    let bar = foo + foo;\n}\n",
        true,
    );

    // Go to line/col (1-based) and verify clamping.
    doc.goto_line_col(2, Some(15));
    assert_eq!(doc.cursor_line_col_1based(), (2, 15));
    doc.goto_line_col(999, None);
    assert_eq!(doc.cursor_line_col_1based(), (5, 1));

    // Matching brackets on nested parens and braces.
    doc.goto_line_col(1, Some(11)); // '{'
    let (open, close) = doc.matching_bracket().expect("matching brace");
    assert_eq!(open, Position::new(0, 10));
    assert_eq!(close, Position::new(3, 0));

    doc.goto_line_col(2, Some(15)); // '(' before 1
    let (p_open, p_close) = doc.matching_bracket().expect("matching paren");
    assert_eq!(p_open.line, 1);
    assert_eq!(p_close.line, 1);
    assert!(p_close.col > p_open.col);

    // Multi-cursor Ctrl+D: select `foo`, add two more occurrences, type `baz`, undo atomically.
    doc.goto_line_col(2, Some(9)); // inside `foo`
    assert!(doc.add_next_occurrence()); // selects first `foo`
    assert_eq!(doc.selected_text().as_deref(), Some("foo"));
    assert!(doc.add_next_occurrence()); // second `foo`
    assert!(doc.add_next_occurrence()); // third `foo`
    assert!(!doc.add_next_occurrence()); // no 4th occurrence
    assert_eq!(doc.all_selections().len(), 3);

    doc.insert_text("baz");
    assert_eq!(doc.line(1), Some("    let baz = (1 + (2 * 3));"));
    assert_eq!(doc.line(2), Some("    let bar = baz + baz;"));
    assert_eq!(doc.all_selections().len(), 3);

    // One undo reverts all 3 cursors atomically.
    assert!(doc.undo());
    assert_eq!(doc.line(1), Some("    let foo = (1 + (2 * 3));"));
    assert_eq!(doc.line(2), Some("    let bar = foo + foo;"));
    assert_eq!(doc.all_selections().len(), 3);

    doc.clear_extra_cursors();
    assert!(!doc.has_extra_cursors());
}
