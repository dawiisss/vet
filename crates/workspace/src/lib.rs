//! Workspace file navigation, symlink-safe previews, sensitive path checks, content search, Git source control, and project task discovery.

mod files;
mod git;
mod scripts;
mod search;

pub use files::{
    DirectoryListing, FilePreview, WorkspaceEntry, is_sensitive_path, list_directory, preview_file,
};
pub use git::{
    ChangeKind, DiffLine, DiffLineKind, GitBranch, GitCommit, GitDiff, GitError, GitFileChange,
    GitStatus, git_branches, git_checkout, git_commit, git_diff, git_discard_tracked, git_log,
    git_pull, git_push, git_repo_root, git_stage, git_stage_all, git_status, git_unstage,
    git_unstage_all,
};
pub use scripts::{DiscoveredTask, TaskSource, discover_scripts};
pub use search::{FileSearchGroup, SearchMatch, SearchOptions, SearchOutcome, search_workspace};
