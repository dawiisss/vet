use std::{ops::Range, path::Path};

const MAX_HIGHLIGHT_LINE_BYTES: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Rust,
    TypeScript,
    JavaScript,
    Python,
    Go,
    C,
    Cpp,
    CSharp,
    Java,
    Kotlin,
    Swift,
    Ruby,
    Php,
    Lua,
    Zig,
    Elixir,
    Haskell,
    Ocaml,
    Scala,
    Dart,
    R,
    Perl,
    Shell,
    PowerShell,
    Sql,
    Html,
    Xml,
    Css,
    Scss,
    Json,
    Yaml,
    Toml,
    Ini,
    Markdown,
    Dockerfile,
    Makefile,
    Nix,
    Hcl,
    Graphql,
    Protobuf,
    Prisma,
    Svelte,
    Vue,
    Latex,
    Diff,
    Assembly,
    Cmake,
    Meson,
    Groovy,
    Clojure,
    Erlang,
    Plain,
}

impl Language {
    pub fn from_path(path: &Path) -> Self {
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            let lower = name.to_ascii_lowercase();
            match lower.as_str() {
                "dockerfile" | "containerfile" => return Self::Dockerfile,
                "makefile" | "gnumakefile" => return Self::Makefile,
                "cmakelists.txt" => return Self::Cmake,
                "meson.build" | "meson_options.txt" => return Self::Meson,
                ".bashrc" | ".bash_profile" | ".profile" | ".zshrc" | ".zprofile" => {
                    return Self::Shell;
                }
                ".env" | ".env.local" | ".env.example" | ".gitconfig" => return Self::Ini,
                "justfile" => return Self::Makefile,
                "jenkinsfile" => return Self::Groovy,
                _ if lower.starts_with("dockerfile.") => return Self::Dockerfile,
                _ => {}
            }
        }
        match path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("rs") => Self::Rust,
            Some("ts" | "tsx" | "mts" | "cts") => Self::TypeScript,
            Some("js" | "jsx" | "mjs" | "cjs") => Self::JavaScript,
            Some("py" | "pyi" | "pyw") => Self::Python,
            Some("go") => Self::Go,
            Some("c" | "h") => Self::C,
            Some("cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" | "mm" | "m") => Self::Cpp,
            Some("cs" | "csx") => Self::CSharp,
            Some("java") => Self::Java,
            Some("kt" | "kts") => Self::Kotlin,
            Some("swift") => Self::Swift,
            Some("rb" | "rake" | "gemspec") => Self::Ruby,
            Some("php" | "phtml") => Self::Php,
            Some("lua" | "luau") => Self::Lua,
            Some("zig") => Self::Zig,
            Some("ex" | "exs") => Self::Elixir,
            Some("hs" | "lhs") => Self::Haskell,
            Some("ml" | "mli") => Self::Ocaml,
            Some("scala" | "sc") => Self::Scala,
            Some("dart") => Self::Dart,
            Some("r" | "rmd") => Self::R,
            Some("pl" | "pm") => Self::Perl,
            Some("sh" | "bash" | "zsh" | "fish" | "ksh") => Self::Shell,
            Some("ps1" | "psm1" | "psd1") => Self::PowerShell,
            Some("sql" | "psql") => Self::Sql,
            Some("html" | "htm" | "xhtml" | "astro") => Self::Html,
            Some("xml" | "svg" | "xhtml2" | "plist" | "csproj") => Self::Xml,
            Some("css") => Self::Css,
            Some("scss" | "sass" | "less") => Self::Scss,
            Some("json" | "json5" | "jsonc") => Self::Json,
            Some("yml" | "yaml") => Self::Yaml,
            Some("toml" | "lock") => Self::Toml,
            Some("ini" | "cfg" | "conf" | "properties" | "env") => Self::Ini,
            Some("md" | "markdown" | "mdx") => Self::Markdown,
            Some("dockerfile") => Self::Dockerfile,
            Some("mk" | "mak") => Self::Makefile,
            Some("nix") => Self::Nix,
            Some("tf" | "tfvars" | "hcl") => Self::Hcl,
            Some("gql" | "graphql") => Self::Graphql,
            Some("proto") => Self::Protobuf,
            Some("prisma") => Self::Prisma,
            Some("svelte") => Self::Svelte,
            Some("vue") => Self::Vue,
            Some("tex" | "sty" | "cls") => Self::Latex,
            Some("diff" | "patch") => Self::Diff,
            Some("asm" | "s" | "nasm") => Self::Assembly,
            Some("cmake") => Self::Cmake,
            Some("groovy" | "gradle") => Self::Groovy,
            Some("clj" | "cljs" | "cljc" | "edn") => Self::Clojure,
            Some("erl" | "hrl") => Self::Erlang,
            _ => Self::Plain,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::TypeScript => "TypeScript",
            Self::JavaScript => "JavaScript",
            Self::Python => "Python",
            Self::Go => "Go",
            Self::C => "C",
            Self::Cpp => "C++",
            Self::CSharp => "C#",
            Self::Java => "Java",
            Self::Kotlin => "Kotlin",
            Self::Swift => "Swift",
            Self::Ruby => "Ruby",
            Self::Php => "PHP",
            Self::Lua => "Lua",
            Self::Zig => "Zig",
            Self::Elixir => "Elixir",
            Self::Haskell => "Haskell",
            Self::Ocaml => "OCaml",
            Self::Scala => "Scala",
            Self::Dart => "Dart",
            Self::R => "R",
            Self::Perl => "Perl",
            Self::Shell => "Shell",
            Self::PowerShell => "PowerShell",
            Self::Sql => "SQL",
            Self::Html => "HTML",
            Self::Xml => "XML",
            Self::Css => "CSS",
            Self::Scss => "SCSS",
            Self::Json => "JSON",
            Self::Yaml => "YAML",
            Self::Toml => "TOML",
            Self::Ini => "INI",
            Self::Markdown => "Markdown",
            Self::Dockerfile => "Dockerfile",
            Self::Makefile => "Makefile",
            Self::Nix => "Nix",
            Self::Hcl => "HCL",
            Self::Graphql => "GraphQL",
            Self::Protobuf => "Protobuf",
            Self::Prisma => "Prisma",
            Self::Svelte => "Svelte",
            Self::Vue => "Vue",
            Self::Latex => "LaTeX",
            Self::Diff => "Diff",
            Self::Assembly => "Assembly",
            Self::Cmake => "CMake",
            Self::Meson => "Meson",
            Self::Groovy => "Groovy",
            Self::Clojure => "Clojure",
            Self::Erlang => "Erlang",
            Self::Plain => "Plain Text",
        }
    }

    fn line_comment(self) -> Option<&'static str> {
        match self {
            Self::Rust
            | Self::TypeScript
            | Self::JavaScript
            | Self::Go
            | Self::C
            | Self::Cpp
            | Self::CSharp
            | Self::Java
            | Self::Kotlin
            | Self::Swift
            | Self::Php
            | Self::Zig
            | Self::Scala
            | Self::Dart
            | Self::Scss
            | Self::Json
            | Self::Hcl
            | Self::Protobuf
            | Self::Prisma
            | Self::Groovy => Some("//"),
            Self::Python
            | Self::Ruby
            | Self::Elixir
            | Self::R
            | Self::Perl
            | Self::Shell
            | Self::PowerShell
            | Self::Yaml
            | Self::Toml
            | Self::Ini
            | Self::Dockerfile
            | Self::Makefile
            | Self::Nix
            | Self::Graphql
            | Self::Cmake
            | Self::Meson => Some("#"),
            Self::Lua | Self::Haskell | Self::Sql => Some("--"),
            Self::Assembly | Self::Clojure => Some(";"),
            Self::Latex | Self::Erlang => Some("%"),
            Self::Ocaml
            | Self::Css
            | Self::Html
            | Self::Xml
            | Self::Svelte
            | Self::Vue
            | Self::Markdown
            | Self::Diff
            | Self::Plain => None,
        }
    }

    pub fn keywords(self) -> &'static [&'static str] {
        match self {
            Self::Rust => &[
                "as", "async", "await", "break", "const", "continue", "crate", "else", "enum",
                "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod",
                "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super",
                "trait", "true", "type", "unsafe", "use", "where", "while",
            ],
            Self::TypeScript | Self::JavaScript | Self::Svelte | Self::Vue => &[
                "as",
                "async",
                "await",
                "break",
                "case",
                "catch",
                "class",
                "const",
                "continue",
                "default",
                "else",
                "enum",
                "export",
                "extends",
                "false",
                "finally",
                "for",
                "from",
                "function",
                "if",
                "import",
                "in",
                "interface",
                "let",
                "new",
                "null",
                "of",
                "return",
                "switch",
                "this",
                "throw",
                "true",
                "try",
                "type",
                "typeof",
                "undefined",
                "var",
                "while",
            ],
            Self::Python => &[
                "and", "as", "assert", "async", "await", "break", "class", "continue", "def",
                "del", "elif", "else", "except", "False", "finally", "for", "from", "global", "if",
                "import", "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass", "raise",
                "return", "True", "try", "while", "with", "yield",
            ],
            Self::Go => &[
                "break",
                "case",
                "chan",
                "const",
                "continue",
                "default",
                "defer",
                "else",
                "false",
                "for",
                "func",
                "go",
                "if",
                "import",
                "interface",
                "map",
                "nil",
                "package",
                "range",
                "return",
                "select",
                "struct",
                "switch",
                "true",
                "type",
                "var",
            ],
            Self::C | Self::Cpp => &[
                "auto",
                "bool",
                "break",
                "case",
                "char",
                "class",
                "const",
                "constexpr",
                "continue",
                "default",
                "double",
                "else",
                "enum",
                "extern",
                "false",
                "float",
                "for",
                "if",
                "inline",
                "int",
                "long",
                "namespace",
                "nullptr",
                "private",
                "public",
                "return",
                "short",
                "sizeof",
                "static",
                "struct",
                "switch",
                "template",
                "true",
                "typedef",
                "typename",
                "unsigned",
                "using",
                "virtual",
                "void",
                "while",
            ],
            Self::CSharp
            | Self::Java
            | Self::Kotlin
            | Self::Swift
            | Self::Scala
            | Self::Dart
            | Self::Groovy => &[
                "abstract",
                "async",
                "await",
                "bool",
                "break",
                "case",
                "catch",
                "class",
                "const",
                "continue",
                "default",
                "else",
                "enum",
                "extends",
                "false",
                "final",
                "finally",
                "for",
                "fun",
                "func",
                "if",
                "implements",
                "import",
                "in",
                "interface",
                "let",
                "new",
                "null",
                "object",
                "override",
                "package",
                "private",
                "protected",
                "public",
                "return",
                "static",
                "struct",
                "super",
                "switch",
                "this",
                "throw",
                "true",
                "try",
                "val",
                "var",
                "void",
                "while",
            ],
            Self::Ruby | Self::Elixir => &[
                "begin",
                "class",
                "def",
                "defmodule",
                "defp",
                "do",
                "else",
                "elsif",
                "end",
                "ensure",
                "false",
                "fn",
                "for",
                "if",
                "in",
                "module",
                "nil",
                "rescue",
                "return",
                "self",
                "then",
                "true",
                "unless",
                "when",
                "while",
                "yield",
            ],
            Self::Php => &[
                "array",
                "class",
                "const",
                "echo",
                "else",
                "elseif",
                "extends",
                "false",
                "foreach",
                "function",
                "if",
                "implements",
                "interface",
                "namespace",
                "new",
                "null",
                "private",
                "protected",
                "public",
                "return",
                "static",
                "true",
                "try",
                "use",
                "while",
            ],
            Self::Lua => &[
                "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if",
                "in", "local", "nil", "not", "or", "repeat", "return", "then", "true", "until",
                "while",
            ],
            Self::Zig => &[
                "and",
                "break",
                "comptime",
                "const",
                "continue",
                "defer",
                "else",
                "enum",
                "error",
                "false",
                "fn",
                "for",
                "if",
                "null",
                "or",
                "pub",
                "return",
                "struct",
                "switch",
                "test",
                "true",
                "try",
                "undefined",
                "union",
                "var",
                "while",
            ],
            Self::Haskell | Self::Ocaml => &[
                "case", "class", "data", "deriving", "do", "else", "fun", "if", "import", "in",
                "instance", "let", "match", "module", "newtype", "of", "open", "rec", "then",
                "type", "val", "where", "with",
            ],
            Self::Shell | Self::PowerShell => &[
                "case", "do", "done", "elif", "else", "esac", "export", "fi", "for", "foreach",
                "function", "if", "in", "local", "param", "return", "set", "then", "until",
                "while",
            ],
            Self::Sql => &[
                "ALTER", "AND", "AS", "ASC", "BY", "CREATE", "DELETE", "DESC", "DISTINCT", "DROP",
                "EXISTS", "FROM", "GROUP", "HAVING", "IN", "INDEX", "INSERT", "INTO", "JOIN",
                "LEFT", "LIMIT", "NOT", "NULL", "ON", "OR", "ORDER", "PRIMARY", "SELECT", "SET",
                "TABLE", "UPDATE", "VALUES", "WHERE", "select", "from", "where", "order", "group",
                "insert", "update", "delete", "create", "table", "index", "join", "limit",
            ],
            Self::Dockerfile => &[
                "ADD",
                "ARG",
                "CMD",
                "COPY",
                "ENTRYPOINT",
                "ENV",
                "EXPOSE",
                "FROM",
                "HEALTHCHECK",
                "LABEL",
                "RUN",
                "SHELL",
                "STOPSIGNAL",
                "USER",
                "VOLUME",
                "WORKDIR",
            ],
            Self::Nix => &[
                "assert", "else", "if", "in", "inherit", "let", "or", "rec", "then", "with",
            ],
            Self::Hcl => &[
                "data", "locals", "module", "output", "provider", "resource", "variable",
            ],
            Self::Graphql | Self::Protobuf | Self::Prisma => &[
                "datasource",
                "enum",
                "extend",
                "generator",
                "import",
                "input",
                "interface",
                "message",
                "model",
                "mutation",
                "oneof",
                "option",
                "package",
                "query",
                "repeated",
                "rpc",
                "scalar",
                "schema",
                "service",
                "syntax",
                "type",
                "union",
            ],
            Self::Json | Self::Toml | Self::Yaml | Self::Ini => &["true", "false", "null"],
            Self::R | Self::Perl | Self::Cmake | Self::Meson | Self::Clojure | Self::Erlang => &[
                "def", "defn", "else", "endif", "false", "fn", "for", "function", "if", "in",
                "let", "my", "null", "return", "set", "sub", "true", "use", "while",
            ],
            Self::Html
            | Self::Xml
            | Self::Css
            | Self::Scss
            | Self::Makefile
            | Self::Latex
            | Self::Assembly
            | Self::Markdown
            | Self::Diff
            | Self::Plain => &[],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Plain,
    Keyword,
    Type,
    String,
    Comment,
    Number,
    Attribute,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub range: Range<usize>,
    pub kind: TokenKind,
}

/// Fast, bounded, panic-free line highlighter across 50+ languages.
pub fn highlight_line(language: Language, line: &str) -> Vec<Token> {
    if line.is_empty() {
        return Vec::new();
    }
    if language == Language::Plain || line.len() > MAX_HIGHLIGHT_LINE_BYTES {
        return vec![Token {
            range: 0..line.len(),
            kind: TokenKind::Plain,
        }];
    }
    if language == Language::Markdown {
        let trimmed = line.trim_start();
        let kind = if trimmed.starts_with('#') {
            TokenKind::Keyword
        } else if trimmed.starts_with("```") {
            TokenKind::Attribute
        } else if trimmed.starts_with('>') {
            TokenKind::Comment
        } else {
            TokenKind::Plain
        };
        return vec![Token {
            range: 0..line.len(),
            kind,
        }];
    }
    if language == Language::Diff {
        let kind = if line.starts_with("@@") {
            TokenKind::Attribute
        } else if line.starts_with('+') && !line.starts_with("+++") {
            TokenKind::String
        } else if line.starts_with('-') && !line.starts_with("---") {
            TokenKind::Keyword
        } else if line.starts_with("diff ") || line.starts_with("index ") {
            TokenKind::Comment
        } else {
            TokenKind::Plain
        };
        return vec![Token {
            range: 0..line.len(),
            kind,
        }];
    }

    let bytes = line.as_bytes();
    let comment_prefix = language.line_comment();
    let keywords = language.keywords();
    let mut tokens = Vec::new();
    let mut i = 0usize;

    while i < bytes.len() {
        if let Some(prefix) = comment_prefix
            && line[i..].starts_with(prefix)
        {
            push_token(&mut tokens, i..bytes.len(), TokenKind::Comment);
            break;
        }
        let b = bytes[i];
        if b == b'"' || (b == b'\'' && language != Language::Rust && language != Language::Ocaml) {
            let quote = b;
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            push_token(&mut tokens, start..i, TokenKind::String);
            continue;
        }
        if (language == Language::Rust && b == b'#' && line[i..].starts_with("#["))
            || (matches!(
                language,
                Language::Python | Language::Java | Language::TypeScript | Language::Kotlin
            ) && b == b'@')
        {
            let start = i;
            if b == b'#' {
                if let Some(end) = line[i..].find(']') {
                    i += end + 1;
                    push_token(&mut tokens, start..i, TokenKind::Attribute);
                    continue;
                }
            } else {
                i += 1;
                while i < bytes.len()
                    && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'.')
                {
                    i += 1;
                }
                push_token(&mut tokens, start..i, TokenKind::Attribute);
                continue;
            }
        }
        if b.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'.')
            {
                i += 1;
            }
            push_token(&mut tokens, start..i, TokenKind::Number);
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let ident = &line[start..i];
            let kind = if keywords.contains(&ident) {
                TokenKind::Keyword
            } else if ident.bytes().next().is_some_and(|c| c.is_ascii_uppercase()) {
                TokenKind::Type
            } else {
                TokenKind::Plain
            };
            push_token(&mut tokens, start..i, kind);
            continue;
        }
        let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
        push_token(&mut tokens, i..i + ch_len, TokenKind::Plain);
        i += ch_len;
    }

    tokens
}

fn push_token(tokens: &mut Vec<Token>, range: Range<usize>, kind: TokenKind) {
    if let Some(last) = tokens.last_mut()
        && last.kind == kind
        && last.range.end == range.start
    {
        last.range.end = range.end;
        return;
    }
    tokens.push(Token { range, kind });
}
