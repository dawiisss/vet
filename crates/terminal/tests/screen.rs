use vet_terminal::{
    Screen, Size,
    ansi::{Color, Rgb},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    term::{TermMode, cell::Flags},
};

fn size() -> Size {
    Size::new(32, 5, 9, 18)
}
fn text(s: &Screen) -> String {
    s.term.bounds_to_string(
        Point::new(s.term.topmost_line(), Column(0)),
        Point::new(s.term.bottommost_line(), s.term.last_column()),
    )
}

#[test]
fn split_sequences_match_single_write_including_history() {
    let bytes="0\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n\x1b]2;Bash – ✓\x1b\\\x1b[38;2;5;120;195mA界e\u{301}\x1b[0m\x1b[6n".as_bytes();
    let mut whole = Screen::new(size());
    let expected = whole.feed(bytes);
    assert_eq!(expected, b"\x1b[5;5R");
    assert_eq!(whole.term.grid().history_size(), 3);
    for mut seed in 0..64usize {
        let mut s = Screen::new(size());
        let mut result = Vec::new();
        let mut remaining = bytes;
        while !remaining.is_empty() {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let len = remaining.len().min(seed % 11 + 1);
            result.extend(s.feed(&remaining[..len]));
            remaining = &remaining[len..];
        }
        assert_eq!(s.title, "Bash – ✓");
        assert_eq!(s.term.grid().cursor.point, whole.term.grid().cursor.point);
        assert_eq!(s.term.total_lines(), whole.term.total_lines());
        for row in whole.term.topmost_line().0..=whole.term.bottommost_line().0 {
            assert_eq!(s.term.grid()[Line(row)], whole.term.grid()[Line(row)]);
        }
        assert_eq!(result, expected);
    }
}

#[test]
fn truecolour_unicode_and_selection() {
    let mut s = Screen::new(size());
    s.feed("\x1b[38;2;1;2;3m界e\u{301}".as_bytes());
    let start = Point::new(Line(0), Column(0));
    let end = Point::new(Line(0), Column(2));
    assert_eq!(
        s.term.grid()[start].fg,
        Color::Spec(Rgb { r: 1, g: 2, b: 3 })
    );
    assert!(s.term.grid()[start].flags.contains(Flags::WIDE_CHAR));
    assert_eq!(s.term.grid()[end].zerowidth(), Some(&['\u{301}'][..]));
    let mut sel = Selection::new(SelectionType::Simple, start, Side::Left);
    sel.update(end, Side::Right);
    s.term.selection = Some(sel);
    assert_eq!(s.term.selection_to_string().as_deref(), Some("界e\u{301}"));
}

#[test]
fn alternate_screen_and_terminal_modes() {
    let mut s = Screen::new(size());
    s.feed(b"normal\x1b[?1049h\x1b[Hother\x1b[?1h\x1b[?2004h\x1b[?1002h\x1b[?1006h");
    assert!(s.term.mode().contains(
        TermMode::APP_CURSOR
            | TermMode::ALT_SCREEN
            | TermMode::BRACKETED_PASTE
            | TermMode::MOUSE_DRAG
            | TermMode::SGR_MOUSE
    ));
    assert!(text(&s).contains("other"));
    s.feed(b"\x1b[?1049l");
    assert!(!s.term.mode().contains(TermMode::ALT_SCREEN));
    assert!(text(&s).contains("normal"));
    assert!(!text(&s).contains("other"));
}

#[test]
fn resize_while_receiving_and_safe_queries() {
    let mut s = Screen::new(size());
    s.feed(b"abc\x1b[");
    s.resize(Size::new(47, 13, 10, 21));
    assert_eq!(s.feed(b"18t"), b"\x1b[8;13;47t");
    assert_eq!(s.feed(b"\x1b[14t"), b"\x1b[4;273;470t");
    assert!(s.feed(b"\x1b]52;c;?\x07\x1b]52;c;Zm9v\x07").is_empty());
}

#[test]
fn search_wraps_and_pages_scrollback() {
    let mut s = Screen::new(size());
    s.feed(b"first hit1\r\n2\r\n3\r\n4\r\n5\r\n6\r\nlast hit2");
    s.term.scroll_display(Scroll::Top);
    s.find("hit[12]", false).unwrap();
    let first = s.found.clone().unwrap();
    s.find("hit[12]", false).unwrap();
    assert_ne!(s.found.as_ref(), Some(&first));
    s.find("hit[12]", true).unwrap();
    assert_eq!(s.found, Some(first));
    assert!(s.find("[", false).unwrap_err().contains("regex"));
    assert_eq!(s.find("absent", false).unwrap_err(), "No matches");
}

// VTE observer check: the second VTE observer can see custom sequences
// without granting output permission to open files or allocate image buffers.
#[test]
fn fragmented_osc_and_sixel_can_be_observed_separately() {
    use alacritty_terminal::vte::{Params, Parser, Perform};
    #[derive(Default)]
    struct Probe {
        edit: Option<String>,
        sixel: bool,
        column: Option<u8>,
    }
    impl Perform for Probe {
        fn osc_dispatch(&mut self, p: &[&[u8]], _: bool) {
            if let [b"999", b"edit", path @ ..] = p {
                self.edit = String::from_utf8(path.join(&b';')).ok();
            }
        }
        fn hook(&mut self, _: &Params, intermediate: &[u8], ignore: bool, action: char) {
            self.sixel = !ignore && intermediate.is_empty() && action == 'q';
        }
        fn put(&mut self, b: u8) {
            if self.sixel && (63..=126).contains(&b) {
                self.column = Some(b - 63);
            }
        }
        fn unhook(&mut self) {
            self.sixel = false;
        }
    }
    let mut probe = Probe::default();
    let mut parser = Parser::new();
    let mut screen = Screen::new(size());
    for byte in b"\x1b]999;edit;a;b.rs\x07\x1bPq~\x1b\\text" {
        parser.advance(&mut probe, &[*byte]);
        screen.feed(&[*byte]);
    }
    assert_eq!(probe.edit.as_deref(), Some("a;b.rs"));
    assert_eq!(probe.column, Some(0b111111));
    assert!(!probe.sixel);
    assert_eq!(text(&screen).trim(), "text");
}

#[test]
fn interrupted_sync_update_flushes_before_exit() {
    let mut s = Screen::new(size());
    s.feed(b"\x1b[?2026hfinal bytes");
    assert!(s.sync_deadline().is_some());
    s.flush_sync();
    assert!(text(&s).contains("final bytes"));
    assert!(s.sync_deadline().is_none());
}

#[test]
fn sixel_decodes_scrolls_and_rejects_malformed_input_safely() {
    let mut s = Screen::new(size());
    // Solid 12x12 green block (#2;2;0;100;0 + two 6-pixel bands of 12 '~' pixels).
    s.feed(b"\x1bPq#2;2;0;100;0#2!12~-!12~\x1b\\");
    assert_eq!(s.images.len(), 1);
    assert_eq!(s.images[0].width, 12);
    assert_eq!(s.images[0].height, 12);
    assert_eq!(s.images[0].anchor_line, 0);
    assert_eq!(s.images[0].spans.len(), 1); // vertically + horizontally coalesced!
    assert_eq!(s.images[0].spans[0].g, 255);

    // Scrolling into history shifts the image anchor upward cleanly.
    s.feed(b"\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n");
    assert!(s.images[0].anchor_line < 0);

    // Malformed / absurdly large repeat count leaves terminal usable and bounded.
    s.feed(b"\x1bPq!999999999~#9999;2;999;999;999~\x1b\\still-alive");
    assert!(text(&s).contains("still-alive"));
}

#[test]
fn link_detection_supports_safe_urls_and_spaced_file_paths() {
    use vet_terminal::{LinkTarget, detect_link_at};
    let dir = std::env::temp_dir().join(format!("vet-links-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let spaced = dir.join("my notes.rs");
    std::fs::write(&spaced, "fn a() {}\n").unwrap();

    // Safe https URL accepted; javascript: and file:// rejected.
    let line = "See https://example.com/docs and javascript:alert(1) and file:///etc/passwd";
    assert_eq!(
        detect_link_at(line, 10, &dir),
        Some(LinkTarget::Url("https://example.com/docs".to_owned()))
    );
    assert_eq!(detect_link_at(line, 38, &dir), None);
    assert_eq!(detect_link_at(line, 62, &dir), None);

    // Quoted file with spaces + :line:col
    let quoted = "open \"my notes.rs\":4:2 now";
    assert_eq!(
        detect_link_at(quoted, 10, &dir),
        Some(LinkTarget::FilePath {
            path: spaced.clone(),
            line: Some(4),
            col: Some(2),
        })
    );

    // Unquoted file with spaces directly on line
    let unquoted = "my notes.rs";
    assert_eq!(
        detect_link_at(unquoted, 4, &dir),
        Some(LinkTarget::FilePath {
            path: spaced.clone(),
            line: None,
            col: None,
        })
    );

    // Box-drawing borders, Markdown parens, balanced Wikipedia parens, and trailing punctuation.
    let boxed = "│http://localhost:5173/│";
    assert_eq!(
        detect_link_at(boxed, 5, &dir),
        Some(LinkTarget::Url("http://localhost:5173/".to_owned()))
    );
    let md = "[docs](https://en.wikipedia.org/wiki/Rust_(programming_language)).";
    assert_eq!(
        detect_link_at(md, 12, &dir),
        Some(LinkTarget::Url(
            "https://en.wikipedia.org/wiki/Rust_(programming_language)".to_owned()
        ))
    );
    // Clicking the trailing closing paren or period outside the URL returns None.
    assert_eq!(detect_link_at(md, md.chars().count() - 2, &dir), None);
    assert_eq!(detect_link_at(md, md.chars().count() - 1, &dir), None);

    // Multi-byte UTF-8 characters (e.g. prompt arrow '➜' and emoji) must never panic at any column.
    let multibyte = "  ➜  ~ \"my notes.rs\":4:2 🔗 https://example.com";
    for col in 0..multibyte.chars().count() {
        let _ = detect_link_at(multibyte, col, &dir);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn screen_detect_link_supports_osc8_wrapped_urls_and_wide_chars() {
    use vet_terminal::{
        LinkTarget,
        index::{Column, Line, Point},
    };
    let dir = std::env::temp_dir();

    // 1. OSC 8 explicit hyperlink with custom label + rejection of unsafe javascript: OSC 8.
    let mut s = Screen::new(Size::new(40, 10, 9, 20));
    s.feed(b"\x1b]8;;https://example.com/osc8\x1b\\Click Here\x1b]8;;\x1b\\ ");
    s.feed(b"\x1b]8;;javascript:alert(1)\x1b\\BadLink\x1b]8;;\x1b\\");
    let matched = s
        .detect_link_at(Point::new(Line(0), Column(3)), &dir)
        .expect("OSC 8 https link should be detected");
    assert_eq!(
        matched.target,
        LinkTarget::Url("https://example.com/osc8".to_owned())
    );
    assert_eq!(matched.cells.len(), "Click Here".len());
    assert_eq!(matched.cells.first(), Some(&Point::new(Line(0), Column(0))));
    assert_eq!(matched.cells.last(), Some(&Point::new(Line(0), Column(9))));
    assert_eq!(
        s.detect_link_at(Point::new(Line(0), Column(13)), &dir),
        None
    );

    // 2. Soft-wrapped URL across two lines in a narrow 30-column screen.
    let mut wrapped = Screen::new(Size::new(30, 10, 9, 20));
    let long_url = "https://example.com/very/long/path/wrapping/nextline";
    wrapped.feed(format!("Go: {long_url}").as_bytes());
    let from_line0 = wrapped
        .detect_link_at(Point::new(Line(0), Column(10)), &dir)
        .expect("wrapped URL should match on first line");
    let from_line1 = wrapped
        .detect_link_at(Point::new(Line(1), Column(5)), &dir)
        .expect("wrapped URL should match on continuation line");
    assert_eq!(from_line0.target, LinkTarget::Url(long_url.to_owned()));
    assert_eq!(from_line0, from_line1);
    assert!(from_line0.cells.iter().any(|p| p.line == Line(0)));
    assert!(from_line0.cells.iter().any(|p| p.line == Line(1)));

    // 3. Wide emoji preceding a URL does not skew column hit-testing.
    let mut wide = Screen::new(Size::new(50, 5, 9, 20));
    wide.feed("🔗🚀 https://example.org/ok".as_bytes());
    // 🔗 takes cols 0..2, 🚀 takes cols 2..4, space is col 4, URL starts at col 5.
    let hit = wide
        .detect_link_at(Point::new(Line(0), Column(5)), &dir)
        .expect("URL after wide emoji should match at exact column");
    assert_eq!(
        hit.target,
        LinkTarget::Url("https://example.org/ok".to_owned())
    );
    assert_eq!(hit.cells.first(), Some(&Point::new(Line(0), Column(5))));
}

#[test]
fn osc_999_edit_requests_parse_safely_across_chunks_and_reject_bad_payloads() {
    let mut screen = Screen::new(Size::new(80, 24, 9, 20));

    // Fragmented OSC 999 with spaces, literal '#', and :line:col.
    screen.feed(b"\x1b]999;edit;my ");
    screen.feed(b"note#1.rs:12:5\x07");
    let reqs = screen.take_edit_requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].raw_path, "my note#1.rs");
    assert_eq!(reqs[0].line, Some(12));
    assert_eq!(reqs[0].col, Some(5));

    // Invalid UTF-8, DEL control characters, and oversized payloads are dropped silently.
    screen.feed(b"\x1b]999;edit;bad\x7fpath\x07");
    screen.feed(b"\x1b]999;edit;bad\xffpath\x07");
    let huge = format!("\x1b]999;edit;{}\x07", "a".repeat(2000));
    screen.feed(huge.as_bytes());
    assert!(screen.take_edit_requests().is_empty());
}

#[test]
fn osc7_and_osc9_9_report_local_cwd_and_reject_remote_or_malformed_payloads() {
    let mut screen = Screen::new(Size::new(80, 24, 9, 20));

    // OSC 7 with empty host and percent-encoded space.
    screen.feed(b"\x1b]7;file:///tmp/my%20project\x07");
    assert_eq!(
        screen.take_reported_cwd(),
        Some(std::path::PathBuf::from("/tmp/my project"))
    );
    assert_eq!(screen.take_reported_cwd(), None);

    // OSC 7 with localhost and ST terminator.
    screen.feed(b"\x1b]7;file://localhost/var/tmp\x1b\\");
    assert_eq!(
        screen.take_reported_cwd(),
        Some(std::path::PathBuf::from("/var/tmp"))
    );

    // OSC 7 from a foreign remote host must be ignored.
    screen.feed(b"\x1b]7;file://remote-prod.example.invalid/etc\x07");
    assert_eq!(screen.take_reported_cwd(), None);

    // OSC 9;9 (Windows Terminal / ConPTY CWD sequence).
    screen.feed(b"\x1b]9;9;/home/dev/work\x1b\\");
    assert_eq!(
        screen.take_reported_cwd(),
        Some(std::path::PathBuf::from("/home/dev/work"))
    );

    // Control characters and oversized payloads are dropped.
    screen.feed(b"\x1b]7;file:///tmp/bad%00path\x07");
    screen.feed(b"\x1b]9;9;/tmp/bad\x7fpath\x07");
    let huge = format!("\x1b]7;file:///{}\x07", "a".repeat(5000));
    screen.feed(huge.as_bytes());
    assert_eq!(screen.take_reported_cwd(), None);
}

#[test]
fn osc52_allows_copy_only_when_enabled_and_never_exposes_reads() {
    let mut screen = Screen::new(Size::new(80, 24, 9, 20));
    assert!(screen.osc52_copy_enabled());

    // Copy "hello" (base64: aGVsbG8=) via OSC 52.
    let reply = screen.feed(b"\x1b]52;c;aGVsbG8=\x07");
    assert!(reply.is_empty());
    assert_eq!(screen.take_clipboard_writes(), vec!["hello".to_owned()]);
    assert!(screen.take_clipboard_writes().is_empty());

    // Clipboard read query (`?`) must NEVER produce a reply.
    let read_reply = screen.feed(b"\x1b]52;c;?\x07");
    assert!(read_reply.is_empty());

    // Disabling OSC 52 drops clipboard store requests.
    screen.set_osc52_copy(false);
    assert!(!screen.osc52_copy_enabled());
    screen.feed(b"\x1b]52;c;aGVsbG8=\x07");
    assert!(screen.take_clipboard_writes().is_empty());
}

#[test]
fn bell_osc9_and_osc777_emit_notifications_without_breaking_osc9_9_cwd() {
    let mut screen = Screen::new(Size::new(80, 24, 9, 20));

    // BEL triggers bell flag.
    screen.feed(b"hi\x07");
    assert!(screen.take_bell());
    assert!(!screen.take_bell());

    // OSC 9;<msg> produces a notification.
    screen.feed(b"\x1b]9;Build finished\x1b\\");
    let notes = screen.take_notifications();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].title, None);
    assert_eq!(notes[0].body, "Build finished");

    // OSC 777;notify;<title>;<body> produces titled notification.
    screen.feed(b"\x1b]777;notify;Cargo;All tests passed\x1b\\");
    let notes = screen.take_notifications();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].title.as_deref(), Some("Cargo"));
    assert_eq!(notes[0].body, "All tests passed");

    // OSC 9;9;<cwd> still routes strictly to CWD, not notifications.
    screen.feed(b"\x1b]9;9;/tmp/work\x1b\\");
    assert!(screen.take_notifications().is_empty());
    assert_eq!(
        screen.take_reported_cwd(),
        Some(std::path::PathBuf::from("/tmp/work"))
    );
}

#[test]
fn osc133_tracks_prompts_jumps_and_extracts_last_command_output() {
    let mut screen = Screen::new(Size::new(80, 6, 9, 20));

    // Emit 10 prompt/command cycles so earlier prompts scroll into scrollback history.
    for i in 0..10 {
        let seq = format!(
            "\x1b]133;A\x07$ \x1b]133;B\x07echo {i}\r\n\x1b]133;C\x07out-{i}-line1\r\nout-{i}-line2\r\n\x1b]133;D;{}\x07",
            if i == 9 { 0 } else { 1 }
        );
        screen.feed(seq.as_bytes());
    }

    assert_eq!(screen.prompts.len(), 10);
    let completed = screen.take_completed_commands();
    assert_eq!(completed.len(), 10);
    assert_eq!(completed.last().and_then(|c| c.exit_code), Some(0));

    // Extract last command output.
    let output = screen.last_command_output().expect("last output");
    assert_eq!(output, "out-9-line1\nout-9-line2");

    // Jump backwards through prompts into scrollback, then forwards again.
    let prev = screen.jump_prompt(true);
    assert!(prev.is_some());
    assert!(screen.term.grid().display_offset() > 0);
    let next = screen.jump_prompt(false);
    assert!(next.is_some());
}

#[test]
fn kitty_graphics_supports_query_direct_chunked_png_place_delete_and_blocks_file_mode() {
    let mut screen = Screen::new(Size::new(80, 24, 9, 20));

    // 1. Capability query returns OK with id.
    let reply = screen.feed(b"\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\");
    assert_eq!(reply, b"\x1b_Gi=31;OK\x1b\\");

    // 2. Direct 2x1 RGBA image (red + blue, full alpha), chunked with m=1 then m=0.
    // Red (255,0,0,255) + Blue (0,0,255,255) = [255,0,0,255, 0,0,255,255] -> base64 "/wAA/wAA//8="
    let reply = screen.feed(b"\x1b_Ga=T,f=32,s=2,v=1,i=7,m=1;/wAA/w\x1b\\\x1b_Gm=0;AA//8=\x1b\\");
    assert_eq!(reply, b"\x1b_Gi=7;OK\x1b\\");
    assert_eq!(screen.images.len(), 1);
    assert_eq!(screen.images[0].kitty_id, Some(7));
    assert_eq!(screen.images[0].width, 2);
    assert_eq!(screen.images[0].height, 1);
    assert!(!screen.images[0].spans.is_empty());

    // 3. Re-place stored image id=7 via a=p.
    let reply = screen.feed(b"\x1b_Ga=p,i=7,q=1\x1b\\");
    assert!(reply.is_empty()); // quiet=1 suppresses OK
    assert_eq!(screen.images.len(), 2);

    // 4. Delete by id removes both placements of id=7.
    screen.feed(b"\x1b_Ga=d,d=i,i=7\x1b\\");
    assert!(screen.images.is_empty());

    // 5. PNG payload (f=100) — encode a real 2x2 RGBA PNG via `png` crate.
    let mut png_bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png_bytes, 2, 2);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().expect("png header");
        writer
            .write_image_data(&[
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
            ])
            .expect("png data");
    }
    const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut b64 = String::new();
    for chunk in png_bytes.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = *chunk.get(1).unwrap_or(&0) as usize;
        let b2 = *chunk.get(2).unwrap_or(&0) as usize;
        b64.push(B64[b0 >> 2] as char);
        b64.push(B64[((b0 & 3) << 4) | (b1 >> 4)] as char);
        if chunk.len() > 1 {
            b64.push(B64[((b1 & 15) << 2) | (b2 >> 6)] as char);
        } else {
            b64.push('=');
        }
        if chunk.len() > 2 {
            b64.push(B64[b2 & 63] as char);
        } else {
            b64.push('=');
        }
    }
    let png_seq = format!("\x1b_Ga=T,f=100,i=9;{b64}\x1b\\");
    let reply = screen.feed(png_seq.as_bytes());
    assert_eq!(reply, b"\x1b_Gi=9;OK\x1b\\");
    assert_eq!(screen.images.len(), 1);
    assert_eq!(screen.images[0].width, 2);
    assert_eq!(screen.images[0].height, 2);

    // 6. File transmission (`t=f`) must be ignored for security.
    let reply = screen.feed(b"\x1b_Ga=T,t=f,f=100,i=99;L2V0Yy9wYXNzd2Q=\x1b\\");
    assert!(reply.is_empty());
    assert_eq!(screen.images.len(), 1);
}
