use std::fs;
use tempfile::tempdir;
use vet_workspace::{TaskSource, discover_scripts};

#[test]
fn discovers_tasks_across_all_seven_ecosystems_without_executing_project_code() {
    let dir = tempdir().unwrap();

    // 1. npm package.json (including unusual target names with colons and shell metacharacters)
    fs::write(
        dir.path().join("package.json"),
        r#"{
          "name": "demo",
          "scripts": {
            "build:prod": "vite build",
            "test:unit": "vitest run",
            "weird$(touch pwned)": "echo literal"
          }
        }"#,
    )
    .unwrap();

    // 2. Cargo.toml
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();

    // 3. Makefile (skipping .PHONY, pattern rules %, variables :=, and leading dashes)
    fs::write(
        dir.path().join("Makefile"),
        r#"
.PHONY: all clean
CC := gcc
%.o: %.c
	$(CC) -c $<
all: build
	@echo ok
deploy/staging:
	@echo staging
"#,
    )
    .unwrap();

    // 4. pyproject.toml (scripts + pytest)
    fs::write(
        dir.path().join("pyproject.toml"),
        r#"
[project.scripts]
serve-api = "app.main:run"

[tool.poe.tasks]
lint = "ruff check ."

[tool.pytest.ini_options]
testpaths = ["tests"]
"#,
    )
    .unwrap();

    // 5. compose.yml
    fs::write(
        dir.path().join("compose.yml"),
        r#"
services:
  postgres:
    image: postgres:16
  redis:
    image: redis:7
"#,
    )
    .unwrap();

    // 6. deno.jsonc (with comments!)
    fs::write(
        dir.path().join("deno.jsonc"),
        r#"{
          // Deno tasks
          "tasks": {
            "dev": "deno run --watch main.ts",
            "fmt": { "command": "deno fmt" }
          }
        }"#,
    )
    .unwrap();

    // 7. Taskfile.yml
    fs::write(
        dir.path().join("Taskfile.yml"),
        r#"
version: '3'
tasks:
  release:
    cmds:
      - echo release
  db:migrate:
    cmds:
      - echo migrate
"#,
    )
    .unwrap();

    let tasks = discover_scripts(dir.path());
    // Must never execute project code during discovery.
    assert!(!dir.path().join("pwned").exists());

    let has = |src: TaskSource, name: &str| tasks.iter().any(|t| t.source == src && t.name == name);
    assert!(has(TaskSource::Npm, "build:prod"));
    assert!(has(TaskSource::Npm, "test:unit"));
    // Unusual npm target passes via `--` as literal argv, never shell-interpolated.
    let weird = tasks
        .iter()
        .find(|t| t.source == TaskSource::Npm && t.name == "weird$(touch pwned)")
        .unwrap();
    assert_eq!(weird.program, if cfg!(windows) { "npm.cmd" } else { "npm" });
    assert_eq!(weird.args, vec!["run", "--", "weird$(touch pwned)"]);

    assert!(has(TaskSource::Cargo, "test"));
    assert!(has(TaskSource::Cargo, "build"));

    assert!(has(TaskSource::Make, "all"));
    assert!(has(TaskSource::Make, "deploy/staging"));
    assert!(!has(TaskSource::Make, ".PHONY"));
    assert!(!has(TaskSource::Make, "%.o"));
    assert!(!has(TaskSource::Make, "CC"));

    assert!(has(TaskSource::Python, "serve-api"));
    assert!(has(TaskSource::Python, "lint"));
    assert!(has(TaskSource::Python, "pytest"));

    assert!(has(TaskSource::DockerCompose, "up"));
    assert!(has(TaskSource::DockerCompose, "logs postgres"));
    assert!(has(TaskSource::DockerCompose, "logs redis"));

    assert!(has(TaskSource::Deno, "dev"));
    assert!(has(TaskSource::Deno, "fmt"));

    assert!(has(TaskSource::Taskfile, "release"));
    assert!(has(TaskSource::Taskfile, "db:migrate"));
}
