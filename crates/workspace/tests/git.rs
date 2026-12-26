use std::{fs, path::Path, process::Command};
use tempfile::tempdir;
use vet_workspace::{
    ChangeKind, GitError, git_branches, git_checkout, git_commit, git_diff, git_discard_tracked,
    git_log, git_pull, git_push, git_stage, git_stage_all, git_status, git_unstage,
    git_unstage_all,
};

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Vet Test")
        .env("GIT_AUTHOR_EMAIL", "test@vet.local")
        .env("GIT_COMMITTER_NAME", "Vet Test")
        .env("GIT_COMMITTER_EMAIL", "test@vet.local")
        .status()
        .expect("run git");
    assert!(status.success(), "git {args:?} failed");
}

fn init_repo_with_bare_remote(base: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let bare = base.join("remote.git");
    let local = base.join("local");
    fs::create_dir_all(&bare).unwrap();
    fs::create_dir_all(&local).unwrap();

    git(&bare, &["init", "--bare", "-b", "main"]);
    git(&local, &["init", "-b", "main"]);
    git(&local, &["config", "core.autocrlf", "false"]);
    git(&local, &["config", "user.name", "Vet Test"]);
    git(&local, &["config", "user.email", "test@vet.local"]);
    git(&local, &["remote", "add", "origin", bare.to_str().unwrap()]);

    fs::write(local.join("README.md"), "# Initial\n").unwrap();
    fs::write(local.join("old_name.rs"), "pub fn old() {}\n").unwrap();
    fs::write(local.join("remove_me.txt"), "bye\n").unwrap();
    fs::write(local.join("file[1].txt"), "bracketed original\n").unwrap();
    fs::write(local.join("file1.txt"), "plain original\n").unwrap();

    git(&local, &["add", "-A"]);
    git(&local, &["commit", "-m", "Initial commit"]);
    git(&local, &["push", "-u", "origin", "main"]);
    (local, bare)
}

#[test]
fn non_repo_returns_not_a_repo() {
    let dir = tempdir().unwrap();
    assert_eq!(git_status(dir.path()), Err(GitError::NotARepo));
}

#[test]
fn partial_staging_renames_deletes_untracked_and_literal_bracketed_filenames() {
    let base = tempdir().unwrap();
    let (local, _bare) = init_repo_with_bare_remote(base.path());

    // 1. Modify BOTH file[1].txt and file1.txt.
    // Staging/unstaging/diffing/discarding `file[1].txt` MUST NOT touch `file1.txt`!
    fs::write(local.join("file[1].txt"), "bracketed modified\n").unwrap();
    fs::write(local.join("file1.txt"), "plain modified\n").unwrap();

    git_stage(&local, &["file[1].txt".to_owned()]).unwrap();
    let st = git_status(&local).unwrap();
    assert_eq!(st.staged.len(), 1);
    assert_eq!(st.staged[0].path, "file[1].txt");
    assert_eq!(st.unstaged.len(), 1);
    assert_eq!(st.unstaged[0].path, "file1.txt");

    // Staged diff on bracketed filename only shows bracketed change.
    let staged_diff = git_diff(&local, "file[1].txt", true, false).unwrap();
    assert_eq!(staged_diff.added, 1);
    assert_eq!(staged_diff.removed, 1);
    assert!(
        staged_diff
            .lines
            .iter()
            .any(|l| l.text == "+bracketed modified")
    );

    // Unstage file[1].txt and discard ONLY file[1].txt -> file1.txt stays modified!
    git_unstage(&local, &["file[1].txt".to_owned()]).unwrap();
    git_discard_tracked(&local, "file[1].txt").unwrap();
    assert_eq!(
        fs::read_to_string(local.join("file[1].txt")).unwrap(),
        "bracketed original\n"
    );
    assert_eq!(
        fs::read_to_string(local.join("file1.txt")).unwrap(),
        "plain modified\n"
    );

    // 2. Partial staging on README.md (staged v2, working tree v3).
    fs::write(local.join("README.md"), "# Staged v2\n").unwrap();
    git_stage(&local, &["README.md".to_owned()]).unwrap();
    fs::write(local.join("README.md"), "# Working v3\n").unwrap();

    // 3. Rename old_name.rs -> new_name.rs, delete remove_me.txt, create untracked note.txt.
    git(&local, &["mv", "old_name.rs", "new_name.rs"]);
    fs::remove_file(local.join("remove_me.txt")).unwrap();
    fs::write(local.join("untracked.txt"), "hello untracked\nline 2\n").unwrap();

    let st = git_status(&local).unwrap();
    assert!(
        st.staged
            .iter()
            .any(|c| c.path == "README.md" && c.kind == ChangeKind::Modified)
    );
    assert!(
        st.unstaged
            .iter()
            .any(|c| c.path == "README.md" && c.kind == ChangeKind::Modified)
    );
    let rename = st
        .staged
        .iter()
        .find(|c| c.path == "new_name.rs")
        .expect("renamed entry");
    assert_eq!(rename.kind, ChangeKind::Renamed);
    assert_eq!(rename.orig_path.as_deref(), Some("old_name.rs"));
    assert!(
        st.unstaged
            .iter()
            .any(|c| c.path == "remove_me.txt" && c.kind == ChangeKind::Deleted)
    );
    assert!(
        st.untracked
            .iter()
            .any(|c| c.path == "untracked.txt" && c.kind == ChangeKind::Untracked)
    );

    // Verify staged vs unstaged diffs on partially staged README.md differ cleanly.
    let d_staged = git_diff(&local, "README.md", true, false).unwrap();
    let d_work = git_diff(&local, "README.md", false, false).unwrap();
    assert!(d_staged.lines.iter().any(|l| l.text == "+# Staged v2"));
    assert!(d_work.lines.iter().any(|l| l.text == "+# Working v3"));

    // Verify untracked file diff synthesizes '+' lines.
    let d_untracked = git_diff(&local, "untracked.txt", false, true).unwrap();
    assert!(d_untracked.untracked);
    assert_eq!(d_untracked.added, 2);

    // Stage all & unstage all roundtrip.
    git_stage_all(&local).unwrap();
    let all_staged = git_status(&local).unwrap();
    assert!(all_staged.unstaged.is_empty());
    assert!(all_staged.untracked.is_empty());
    git_unstage_all(&local).unwrap();
    assert!(git_status(&local).unwrap().staged.is_empty());
}

#[test]
fn commit_graph_branches_checkout_push_and_pull_against_local_bare_remote() {
    let base = tempdir().unwrap();
    let (local, bare) = init_repo_with_bare_remote(base.path());

    // Commit locally and push to bare remote.
    fs::write(local.join("README.md"), "# Updated\n").unwrap();
    git_stage(&local, &["README.md".to_owned()]).unwrap();
    let msg = git_commit(&local, "Update readme").unwrap();
    assert!(msg.contains("Update readme"));

    let st_ahead = git_status(&local).unwrap();
    assert_eq!(st_ahead.branch, "main");
    assert_eq!(st_ahead.ahead, 1);
    assert_eq!(st_ahead.behind, 0);

    git_push(&local).unwrap();
    assert_eq!(git_status(&local).unwrap().ahead, 0);

    // Create a second clone, commit & push to bare remote -> local is behind by 1 -> git_pull catches up.
    let peer = base.path().join("peer");
    git(
        base.path(),
        &["clone", bare.to_str().unwrap(), peer.to_str().unwrap()],
    );
    git(&peer, &["config", "user.name", "Peer"]);
    git(&peer, &["config", "user.email", "peer@vet.local"]);
    fs::write(peer.join("peer.txt"), "from peer\n").unwrap();
    git(&peer, &["add", "-A"]);
    git(&peer, &["commit", "-m", "Peer commit"]);
    git(&peer, &["push", "origin", "main"]);

    git(&local, &["fetch", "origin"]);
    assert_eq!(git_status(&local).unwrap().behind, 1);
    git_pull(&local).unwrap();
    assert_eq!(git_status(&local).unwrap().behind, 0);
    assert!(local.join("peer.txt").exists());

    // Log graph lists all 3 commits in reverse chronological order.
    let log = git_log(&local, 20).unwrap();
    assert_eq!(log.len(), 3);
    assert_eq!(log[0].subject, "Peer commit");
    assert_eq!(log[1].subject, "Update readme");
    assert_eq!(log[2].subject, "Initial commit");

    // Branches + checkout.
    git(&local, &["branch", "feature-x"]);
    let branches = git_branches(&local).unwrap();
    assert!(branches.iter().any(|b| b.name == "main" && b.current));
    assert!(branches.iter().any(|b| b.name == "feature-x" && !b.current));
    git_checkout(&local, "feature-x").unwrap();
    assert_eq!(git_status(&local).unwrap().branch, "feature-x");
}
