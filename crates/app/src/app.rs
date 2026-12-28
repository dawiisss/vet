use crate::{
    chrome_ui::{
        ConnectionsPanelState, ConnectionsTab, ContextMenuKind, ContextMenuState, DockerPanelState,
        DockerSubTab, GitPanelState, GitSubTab, HelpOverlay, HistoryViewerState,
        PendingConnectAction, PendingHostTrust, PortsPanelState, PreviewModalState,
        ScriptsPanelState, SidebarData, SidebarDragView, SystemPanelState, UpdateUiState,
        WorkspaceBrowserState, WorkspaceSearchState, view_context_menu, view_detached_bar,
        view_diff_overlay, view_help_overlay, view_preview_modal, view_sidebar, view_title_bar,
    },
    divider::{ResizableSidebar, SplitDivider},
    drag::{DragTile, DropEdge, SplitDropTarget, SplitDropZone},
    editor_surface::EditorSurface,
    input,
    navigation::{PaneEntry, PaneStatus, foreground_job, project_root},
    palette_ui::{
        PaletteCatalog, PaletteItem, PaletteMode, PaletteMove, PaletteState, palette_page_size,
        scan_workspace_files, view_palette,
    },
    surface::Surface,
    theme_ui::{CustomThemeDraft, SettingsTab, iced_theme, to_iced, view_settings},
    ui_style::{
        accent_pill_btn, danger_btn, ghost_btn, pill_badge, primary_btn, secondary_btn,
        styled_tooltip, tab_bar_btn, toggle_pill_btn,
    },
};
use iced::{
    Element, Fill, Font, Length, Point, Rectangle, Renderer, Size as IcedSize, Subscription, Task,
    Theme,
    advanced::{Clipboard, Layout, Shell, Widget, input_method, layout, widget::Tree},
    clipboard, event,
    keyboard::{
        self, Key, Modifiers,
        key::{Code, Named, Physical},
    },
    mouse,
    widget::{
        button, column, container, mouse_area, row, space, stack, text,
        tooltip::Position as TooltipPosition,
    },
    window,
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};
#[cfg(target_os = "linux")]
use vet_core::APP_ID;
use vet_core::{
    ActivityState, Command, DocumentId, FocusContext, HibernationPolicy, KeyMap, KeyStroke, PaneId,
    PaneKind, Recents, Revision, SessionId, SplitDirection, SplitNode, TabId, TabState,
    ThemePalette, TransferId, TransferScope, WINDOW_TITLE, WindowId, Workspace,
};
use vet_editor::{Document, MAX_FILE_BYTES, Position, write_save};
use vet_platform::{
    DockerAction, DockerClient, DockerContainer, DockerError, DockerImage, InstallMode,
    ListeningPort, SystemMonitor, build_docker_exec_args, check_controlled_restart,
    detect_install_mode, list_listening_ports, stop_listening_port,
};
use vet_remote::{
    ActiveTunnelInfo, ConflictPolicy, DetectedSshTarget, HostKeyStore, KeyringBackend,
    RemoteDirEntry, RemoteFileContent, RemoteFilePreview, SecretKind, SecretString, SftpManager,
    SshAuthType, SshHost, SshHostStore, SshTunnel, TemporarySecretStore, TransferReceipt,
    TrustDecision, TunnelManager, build_alias_ssh_args, build_interactive_ssh_args,
    default_keyring, detect_ssh_targets_for_pids, discover_ssh_config_aliases, join_remote_path,
    parent_remote_path, probe_host_keys,
};
use vet_storage::{
    ClipboardStore, CursorPreference, EditorOpenMode, HistorySession, HistoryStore,
    PreviewOpenMode, ProfileStore, ReloadOutcome, RendererPreference, SESSION_SCHEMA_VERSION,
    SessionStore, SettingsStore, ShellProfile, SidebarPlacement, SnapshotNode, SnapshotPane,
    SnapshotTab, SnippetStore, TabBarPosition, WorkspaceSnapshot, now_epoch_ms,
};
use vet_terminal::{
    Batch, Launch, LinkTarget, OscEditRequest, Output, Screen, Session, Size, grid::Scroll,
    term::TermMode,
};
use vet_workspace::{
    SearchOptions, SearchOutcome, discover_scripts, git_branches, git_checkout, git_commit,
    git_create_branch, git_delete_branch, git_diff, git_discard_hunk, git_discard_tracked, git_log,
    git_pull, git_push, git_stage, git_stage_all, git_stage_hunk, git_stash_apply, git_stash_drop,
    git_stash_list, git_stash_pop, git_stash_push, git_status, git_unstage, git_unstage_all,
    git_unstage_hunk, is_sensitive_path, list_directory, preview_file, search_workspace,
};

/// Bounded byte queue retained per hibernated terminal before draining into the bounded screen.
const HIBERNATE_QUEUE_CAP: usize = 512 * 1024;

pub fn window_settings() -> window::Settings {
    window::Settings {
        size: IcedSize::new(1000., 700.),
        min_size: Some(IcedSize::new(400., 300.)),
        decorations: false,
        exit_on_close_request: false,
        icon: crate::icons::app_window_icon(),
        #[cfg(target_os = "linux")]
        platform_specific: window::settings::PlatformSpecific {
            application_id: APP_ID.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

#[derive(Clone, Debug)]
pub enum Message {
    WindowOpened,
    WindowCloseRequested(window::Id),
    WindowClosed(window::Id),
    WindowDrag(WindowId),
    WindowMinimize(WindowId),
    WindowToggleMaximize(WindowId),
    WindowCloseButton(WindowId),
    WindowFocus(WindowId, bool),
    FocusPane(WindowId, PaneId),
    NewTab(WindowId),
    SelectTab(WindowId, TabId),
    CloseTab(WindowId, TabId),
    MoveTab(WindowId, TabId, isize),
    StartRenameTab(WindowId, TabId),
    CommitRenameTab(WindowId),
    CancelRenameTab(WindowId),
    TabDragPress(WindowId, TabId, Point),
    TabDragHover(WindowId, usize, Point),
    TabDragSplitZone(WindowId, Option<SplitDropZone>),
    TabDragEnd(WindowId),
    SplitPane {
        window: WindowId,
        target: PaneId,
        direction: SplitDirection,
    },
    ResizeDivider {
        window: WindowId,
        tab: TabId,
        path: Vec<usize>,
        divider_index: usize,
        delta_fraction: f32,
    },
    ResetDivider {
        window: WindowId,
        tab: TabId,
        path: Vec<usize>,
    },
    ExtractPane(WindowId, PaneId),
    UnsplitTab(WindowId, TabId, PaneId),
    Resize {
        window: WindowId,
        session: SessionId,
        size: Size,
    },
    FlushSync(SessionId),
    Received(SessionId, Batch),
    Key(WindowId, keyboard::Event),
    Ime(WindowId, input_method::Event),
    TerminalMouse {
        window: WindowId,
        session: SessionId,
        event: mouse::Event,
        position: Option<Point>,
    },
    EditorViewport {
        window: WindowId,
        doc: DocumentId,
        visible_lines: usize,
    },
    EditorClick {
        window: WindowId,
        doc: DocumentId,
        pos: Position,
    },
    EditorDrag {
        window: WindowId,
        doc: DocumentId,
        pos: Position,
    },
    EditorMouseUp {
        window: WindowId,
        doc: DocumentId,
    },
    EditorScroll {
        window: WindowId,
        doc: DocumentId,
        delta: isize,
    },
    Paste(WindowId, Option<String>),
    Find(WindowId),
    CloseBar(WindowId),
    NextMatch(WindowId, bool),
    OpenFilePrompt(WindowId),
    SaveDocument(WindowId, DocumentId),
    DocumentSaved {
        doc: DocumentId,
        result: Result<(Revision, u64), String>,
    },
    ClosePane(WindowId, PaneId),
    RestartTerminal(WindowId, SessionId),
    Detach {
        window: WindowId,
        scope: TransferScope,
        staged: bool,
    },
    ReattachTab(WindowId),
    TransferWindowOpened(TransferId, window::Id),
    CommitTransfer(TransferId),
    CancelTransfer(TransferId),
    RequestCloseWindow(WindowId),
    ConfirmSaveAndClose(WindowId),
    ConfirmDiscardClose(WindowId),
    CancelDirtyClose(WindowId),
    // Settings, themes, and JSON5 hot reload
    ToggleSettings(WindowId),
    SettingsSelectTab(WindowId, SettingsTab),
    SelectTheme(String),
    SetFontSize(f32),
    SetOpacity(f32),
    SetCursorStyle(CursorPreference),
    SetMaxActiveTerminals(usize),
    SetRendererPref(RendererPreference),
    EditCustomTheme(WindowId, String),
    DeleteCustomTheme(String),
    CustomThemeNameChanged(WindowId, String),
    CustomThemeTokenChanged(WindowId, String, String),
    CloneActiveToCustomTheme(WindowId),
    SaveCustomTheme(WindowId),
    ReloadConfigNow,
    ConfigFileChanged,
    GlobalEscape,
    // Command palette & unified command dispatch
    TogglePalette(WindowId, PaletteMode),
    PaletteClose(WindowId),
    PaletteClear(WindowId),
    PaletteMove(WindowId, PaletteMove),
    Ignore,
    PaletteFilesScanned(WindowId, u64, PathBuf, Vec<String>),
    PaletteExecute(WindowId, usize),
    // Batch 4: links, cursor blink, tab position, sidebar shell, help overlays
    ActivateLink(WindowId, LinkTarget),
    WindowModifiers(window::Id, Modifiers),
    ToggleCursorBlink,
    ToggleOsc52Copy,
    ToggleTerminalNotifications,
    ToggleEditorWordWrap,
    ToggleBroadcastInput(WindowId),
    CopyLastCommandOutput(WindowId),
    GoToLinePrompt(WindowId),
    BlinkTick,
    SetTabBarPosition(TabBarPosition),
    SetPreviewOpenMode(PreviewOpenMode),
    SetEditorOpenMode(EditorOpenMode),
    PreviewClipboardItem(WindowId, String),
    ClosePreviewModal(WindowId),
    PromotePreviewModal(WindowId, PreviewOpenMode),
    CopyPreviewModal(WindowId),
    PromoteDiffOverlay(WindowId, PreviewOpenMode),
    PromoteHistoryViewer(WindowId, PreviewOpenMode),
    CloseModalEditor(WindowId),
    PromoteModalEditor(WindowId, EditorOpenMode),
    PreviewWindowOpened(window::Id),
    ToggleSidebar,
    ToggleSidebarPlacement,
    SelectSidebarPanel(WindowId, String),
    MoveSidebarPanel(String, isize),
    SidebarDragPress(WindowId, String, Point),
    SidebarDragHover(WindowId, usize, Point),
    SidebarDragEnd(WindowId),
    SidebarResizeDelta(f32),
    SidebarResizeCommit,
    SidebarResizeReset,
    OpenWorkspaceFile(WindowId, String),
    // Workspace file browser and global content search
    WorkspaceEnterDir(WindowId, PathBuf),
    WorkspaceGoUp(WindowId),
    WorkspaceFollowCwd(WindowId),
    WorkspaceToggleHidden(WindowId),
    WorkspaceShowMore(WindowId),
    WorkspacePreviewFile(WindowId, PathBuf),
    WorkspaceClosePreview(WindowId),
    WorkspaceSearchPrompt(WindowId),
    WorkspaceSearchToggleCase(WindowId),
    WorkspaceSearchToggleWord(WindowId),
    WorkspaceSearchToggleRegex(WindowId),
    WorkspaceSearchCancel(WindowId),
    WorkspaceSearchClear(WindowId),
    WorkspaceSearchFinished {
        window: WindowId,
        seq: u64,
        outcome: SearchOutcome,
    },
    OpenSearchMatch {
        window: WindowId,
        path: PathBuf,
        line: usize,
        col: usize,
    },
    ShowHelpOverlay(WindowId, HelpOverlay),
    CloseHelpOverlay(WindowId),
    // Session snapshots, named workspaces, and staged startup recovery
    SaveSessionNow(WindowId),
    SaveNamedWorkspacePrompt(WindowId),
    RestoreNamedWorkspace(WindowId, String),
    DeleteNamedWorkspace(WindowId, String),
    RetryRecovery(WindowId),
    AdoptCurrentLayout(WindowId),
    // Shell profiles, snippets, clipboard history, and SQLite FTS5 history
    AddProfilePrompt(WindowId),
    LaunchShellProfile(WindowId, String),
    DeleteShellProfile(WindowId, String),
    AddSnippetPrompt(WindowId),
    InjectSnippet(WindowId, String),
    DeleteSnippet(WindowId, String),
    PasteClipboardItem(WindowId, String),
    CopyClipboardItem(WindowId, String),
    DeleteClipboardItem(WindowId, String),
    ClearClipboard(WindowId),
    ToggleHistoryLogging(WindowId),
    SearchHistoryPrompt(WindowId),
    ClearHistoryFilter(WindowId),
    ViewHistorySession(WindowId, String),
    CloseHistoryViewer(WindowId),
    LoadOlderScrollback(WindowId),
    DeleteHistorySession(WindowId, String),
    ClearHistory(WindowId),
    RetryHistoryDb(WindowId),
    // Git source control and native diff viewer
    GitRefresh(WindowId),
    GitSelectTab(WindowId, GitSubTab),
    GitStageFile(WindowId, String),
    GitUnstageFile(WindowId, String),
    GitStageAll(WindowId),
    GitUnstageAll(WindowId),
    GitRequestDiscard(WindowId, String),
    GitConfirmDiscard(WindowId, String),
    GitCancelDiscard(WindowId),
    GitCommitPrompt(WindowId),
    GitOpenDiff {
        window: WindowId,
        path: String,
        staged: bool,
        untracked: bool,
    },
    GitCloseDiff(WindowId),
    GitCheckoutBranch(WindowId, String),
    GitCreateBranchPrompt(WindowId),
    GitDeleteBranch(WindowId, String),
    GitStashPushPrompt(WindowId),
    GitStashPushUntracked(WindowId),
    GitStashPop(WindowId, usize),
    GitStashApply(WindowId, usize),
    GitStashDrop(WindowId, usize),
    GitStageHunk(WindowId, usize),
    GitUnstageHunk(WindowId, usize),
    GitDiscardHunk(WindowId, usize),
    GitPull(WindowId),
    GitPush(WindowId),
    // Project scripts discovery, editor find/replace, and safe OSC 999 edit requests
    ScriptsRefresh(WindowId),
    ScriptsRunTask(WindowId, String),
    ReplacePrompt(WindowId),
    ConfirmOscEdit(WindowId),
    DismissOscEdit(WindowId),
    RemoteSelectTab(WindowId, ConnectionsTab),
    RemoteRefresh(WindowId),
    RemoteAddHostPrompt(WindowId),
    RemoteEditHostPrompt(WindowId, String),
    RemoteDeleteHost(WindowId, String),
    RemoteAddTunnelPrompt(WindowId, String),
    RemoteStartTunnel(WindowId, String, String),
    RemoteStopTunnel(WindowId, String),
    RemoteDeleteTunnel(WindowId, String, String),
    RemotePromptSecret(WindowId, String),
    RemoteConnectSsh(WindowId, String),
    RemoteConnectSftp(WindowId, String),
    RemoteConnectAliasSsh(WindowId, String),
    RemoteConnectAliasSftp(WindowId, String),
    RemoteConnectDetectedSftp(WindowId, DetectedSshTarget),
    RemoteOpenSftpBrowser(WindowId),
    RemoteTrustApprove(WindowId),
    RemoteTrustReplace(WindowId),
    RemoteTrustCancel(WindowId),
    RemoteDisconnectSftp(WindowId),
    RemoteSftpGoUp(WindowId),
    RemoteSftpGoHome(WindowId),
    RemoteSftpToggleHidden(WindowId),
    RemoteSftpEnterDir(WindowId, String),
    RemoteSftpPreviewFile(WindowId, String),
    RemoteSftpClosePreview(WindowId),
    RemoteSftpOpenFile(WindowId, String),
    RemoteSftpUploadPrompt(WindowId),
    RemoteSftpDownloadFile(WindowId, String),
    RemoteSftpCycleConflict(WindowId),
    RemoteSftpCancelTransfer(WindowId),
    RemoteSftpDirLoaded {
        win: WindowId,
        seq: u64,
        host: SshHost,
        result: Result<(u64, String, Vec<RemoteDirEntry>), String>,
    },
    RemoteSftpPreviewLoaded {
        win: WindowId,
        seq: u64,
        result: Result<RemoteFilePreview, String>,
    },
    RemoteSftpFileLoaded {
        win: WindowId,
        host_id: String,
        host_label: String,
        result: Result<RemoteFileContent, String>,
    },
    RemoteSftpTransferDone {
        win: WindowId,
        label: String,
        result: Result<TransferReceipt, String>,
    },
    OpenExternalUrl(WindowId, String),
    DockerSelectTab(WindowId, DockerSubTab),
    DockerRefresh(WindowId),
    DockerLoaded {
        win: WindowId,
        containers: Result<Vec<DockerContainer>, DockerError>,
        images: Result<Vec<DockerImage>, DockerError>,
    },
    DockerRunAction(WindowId, String, DockerAction),
    DockerRequestRemove(WindowId, String),
    DockerConfirmRemove(WindowId),
    DockerCancelRemove(WindowId),
    DockerActionDone {
        win: WindowId,
        action_label: String,
        result: Result<(), String>,
    },
    DockerFetchLogs(WindowId, String),
    DockerLogsLoaded {
        win: WindowId,
        target: String,
        result: Result<String, String>,
    },
    DockerCloseLogs(WindowId),
    DockerExecContainer(WindowId, String),
    PortsRefresh(WindowId),
    PortsRequestStop(WindowId, ListeningPort),
    PortsConfirmStop(WindowId),
    PortsCancelStop(WindowId),
    SystemRefreshNow(WindowId),
    SystemMonitorTick,
    CheckForUpdates(WindowId),
    RequestUpdateRestart(WindowId),
    CancelUpdateRestart(WindowId),
    OpenContextMenu(WindowId, Point, ContextMenuKind),
    OpenContextMenuAtCursor(WindowId, ContextMenuKind),
    CloseContextMenu(WindowId),
    ContextMenuAction(WindowId, Box<Message>),
    WindowCursorMoved(window::Id, Point),
    WindowResized(window::Id, IcedSize),
    DetachTabById(WindowId, TabId),
    SetSidebarPlacement(SidebarPlacement),
    ContextCopyTerminal(WindowId, SessionId),
    ContextCopyEditor(WindowId, DocumentId),
    ContextPaste(WindowId),
    ContextClearTerminal(WindowId, SessionId),
}

pub struct BootConfig {
    pub launch: Launch,
    pub edit_paths: Vec<PathBuf>,
    pub close_on_exit: bool,
    pub max_active_override: Option<usize>,
    pub config_path: PathBuf,
    pub data_path: PathBuf,
    pub state_path: PathBuf,
    pub has_cli_override: bool,
}

#[derive(Clone, Debug)]
struct RecoveryState {
    snapshot: Option<WorkspaceSnapshot>,
    error: String,
    from_disk: bool,
}

pub struct TerminalPane {
    pub screen: Screen,
    pub preedit: Option<input_method::Preedit>,
    pub mouse: input::Pointer,
    pub launch: Launch,
    pub session: Option<Session>,
    last_cwd: Option<PathBuf>,
    pub started: bool,
    pub notice: Option<String>,
    pub unread_alert: Option<String>,
    pub activity: ActivityState,
    pub history_id: Option<String>,
    hibernated_queue: VecDeque<Vec<u8>>,
    hibernated_bytes: usize,
}

impl TerminalPane {
    pub fn new(launch: Launch) -> Self {
        Self {
            screen: Screen::new(Size::new(80, 24, 9, 20)),
            preedit: None,
            mouse: Default::default(),
            launch,
            session: None,
            started: false,
            notice: None,
            unread_alert: None,
            activity: ActivityState::Foreground,
            history_id: None,
            last_cwd: None,
            hibernated_queue: VecDeque::new(),
            hibernated_bytes: 0,
        }
    }

    pub fn from_started(launch: Launch, size: Size, session: Session) -> Self {
        Self {
            screen: Screen::new(size),
            preedit: None,
            mouse: Default::default(),
            launch,
            session: Some(session),
            started: true,
            notice: None,
            unread_alert: None,
            activity: ActivityState::Foreground,
            history_id: None,
            last_cwd: None,
            hibernated_queue: VecDeque::new(),
            hibernated_bytes: 0,
        }
    }

    fn process_cwd(&self) -> Option<PathBuf> {
        #[cfg(target_os = "linux")]
        if let Some(pid) = self.session.as_ref().and_then(Session::pid) {
            return fs::read_link(format!("/proc/{pid}/cwd")).ok();
        }
        None
    }

    fn navigation_title(&self, cwd: &Path, include_shell: bool) -> String {
        let shell = Path::new(&self.launch.program)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        let title = &self.screen.title;
        if !title.is_empty() && !title.eq_ignore_ascii_case(&shell) {
            return if include_shell {
                format!("{title} · {shell}")
            } else {
                title.clone()
            };
        }
        let folder = display_home_path(cwd);
        // The parent disambiguates equally named subdirectories such as two src folders.
        let short = Path::new(&folder)
            .components()
            .rev()
            .take(2)
            .collect::<Vec<_>>();
        let label = short.into_iter().rev().collect::<PathBuf>();
        if !include_shell && label == Path::new("~") {
            return shell.into_owned();
        }
        format!("{} · {shell}", label.display())
    }

    pub fn needs_size(&self, size: Size) -> bool {
        !self.started || size != self.screen.size
    }

    pub fn start(&mut self, id: SessionId, size: Size) -> Task<Message> {
        self.started = true;
        self.notice = None;
        self.screen = Screen::new(size);
        match Session::spawn(&self.launch, size) {
            Ok(session) => self.session = Some(session),
            Err(e) => self.notice = Some(format!("Launch failed · {e}")),
        }
        self.receive(id)
    }

    pub fn receive(&self, id: SessionId) -> Task<Message> {
        match &self.session {
            Some(s) => Task::perform(s.next_batch(), move |batch| Message::Received(id, batch)),
            None => Task::none(),
        }
    }

    pub fn send(&mut self, data: Vec<u8>) {
        if let Some(s) = &self.session
            && let Err(e) = s.write(data)
        {
            self.notice = Some(e.to_string());
        }
    }

    pub fn type_bytes(&mut self, data: Vec<u8>) {
        self.screen.term.scroll_display(Scroll::Bottom);
        self.screen.term.selection = None;
        self.notice = None;
        self.send(data);
    }

    fn queue_hibernated(&mut self, data: Vec<u8>) {
        self.hibernated_bytes = self.hibernated_bytes.saturating_add(data.len());
        self.hibernated_queue.push_back(data);
        while self.hibernated_bytes > HIBERNATE_QUEUE_CAP
            && let Some(oldest) = self.hibernated_queue.pop_front()
        {
            self.hibernated_bytes = self.hibernated_bytes.saturating_sub(oldest.len());
            let reply = self.screen.feed(&oldest);
            if !reply.is_empty() {
                self.send(reply);
            }
        }
    }

    fn flush_hibernated(&mut self) {
        while let Some(chunk) = self.hibernated_queue.pop_front() {
            self.hibernated_bytes = self.hibernated_bytes.saturating_sub(chunk.len());
            let reply = self.screen.feed(&chunk);
            if !reply.is_empty() {
                self.send(reply);
            }
        }
        if let Some(cwd) = self.screen.take_reported_cwd().filter(|p| p.is_dir()) {
            self.last_cwd = Some(cwd);
        }
        self.hibernated_bytes = 0;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteDocTarget {
    pub host_id: String,
    pub host_label: String,
    pub connection_id: u64,
    pub remote_path: String,
}

pub struct EditorPane {
    pub doc: Document,
    pub remote: Option<RemoteDocTarget>,
    pub preedit: Option<input_method::Preedit>,
    pub selecting: bool,
    pub visible_lines: usize,
    pub notice: Option<String>,
}

impl EditorPane {
    pub fn new(doc: Document) -> Self {
        Self {
            doc,
            remote: None,
            preedit: None,
            selecting: false,
            visible_lines: 24,
            notice: None,
        }
    }

    pub fn new_remote(doc: Document, target: RemoteDocTarget) -> Self {
        Self {
            doc,
            remote: Some(target),
            preedit: None,
            selecting: false,
            visible_lines: 24,
            notice: None,
        }
    }

    pub fn display_title(&self) -> String {
        if let Some(remote) = &self.remote {
            format!("[SSH:{}] {}", remote.host_label, self.doc.title())
        } else {
            self.doc.title()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum BottomBar {
    #[default]
    None,
    Find {
        query: String,
        error: Option<String>,
    },
    OpenFile {
        input: String,
        error: Option<String>,
    },
    SaveWorkspace {
        input: String,
        error: Option<String>,
    },
    AddProfile {
        input: String,
        error: Option<String>,
    },
    AddSnippet {
        input: String,
        error: Option<String>,
    },
    SearchHistory {
        query: String,
    },
    WorkspaceSearch {
        query: String,
    },
    GitCommit {
        message: String,
        error: Option<String>,
    },
    Replace {
        input: String,
        error: Option<String>,
    },
    AddSshHost {
        edit_id: Option<String>,
        input: String,
        error: Option<String>,
    },
    SshSecretPrompt {
        host_id: String,
        host_label: String,
        kind: SecretKind,
        save_to_keyring: bool,
        input: String,
        error: Option<String>,
    },
    SftpUpload {
        input: String,
        error: Option<String>,
    },
    GoToLine {
        input: String,
        error: Option<String>,
    },
    GitCreateBranch {
        input: String,
        error: Option<String>,
    },
    GitStashPush {
        input: String,
        error: Option<String>,
    },
    AddSshTunnel {
        host_id: String,
        host_name: String,
        input: String,
        error: Option<String>,
    },
}

enum BarEdit<'a> {
    Insert(&'a str),
    Backspace,
}

impl BottomBar {
    fn set_error(&mut self, value: Option<String>) {
        match self {
            Self::None | Self::SearchHistory { .. } | Self::WorkspaceSearch { .. } => {}
            Self::Find { error, .. }
            | Self::OpenFile { error, .. }
            | Self::AddSnippet { error, .. }
            | Self::SaveWorkspace { error, .. }
            | Self::AddProfile { error, .. }
            | Self::SshSecretPrompt { error, .. }
            | Self::GitCommit { error, .. }
            | Self::Replace { error, .. }
            | Self::AddSshHost { error, .. }
            | Self::SftpUpload { error, .. }
            | Self::GoToLine { error, .. }
            | Self::GitCreateBranch { error, .. }
            | Self::GitStashPush { error, .. }
            | Self::AddSshTunnel { error, .. } => *error = value,
        }
    }

    fn edit(&mut self, edit: BarEdit<'_>) {
        let (input, limit): (&mut String, usize) = match self {
            Self::None => return,
            Self::SearchHistory { query } | Self::WorkspaceSearch { query } => (query, 256),
            Self::OpenFile { input, .. } | Self::AddSnippet { input, .. } => (input, 1024),
            Self::SaveWorkspace { input, .. }
            | Self::GoToLine { input, .. }
            | Self::GitCreateBranch { input, .. } => (input, 64),
            Self::AddProfile { input, .. }
            | Self::SshSecretPrompt { input, .. }
            | Self::GitStashPush { input, .. }
            | Self::AddSshTunnel { input, .. } => (input, 256),
            Self::Find { query: input, .. }
            | Self::GitCommit { message: input, .. }
            | Self::Replace { input, .. }
            | Self::AddSshHost { input, .. }
            | Self::SftpUpload { input, .. } => (input, 512),
        };
        match edit {
            BarEdit::Insert(content) => {
                let remaining = limit.saturating_sub(input.chars().count());
                input.extend(content.chars().filter(|c| !c.is_control()).take(remaining));
            }
            BarEdit::Backspace => {
                input.pop();
            }
        }
        self.set_error(None);
    }
}

#[derive(Clone, Debug)]
struct PendingOscEdit {
    path: PathBuf,
    line: Option<usize>,
    col: Option<usize>,
    reason: String,
}

#[derive(Clone, Debug)]
struct TabRenameState {
    tab_id: TabId,
    draft: String,
    select_all: bool,
}

#[derive(Clone, Debug)]
struct TabDragState {
    tab_id: TabId,
    start_pos: Point,
    active: bool,
    target_index: Option<usize>,
    split_zone: Option<SplitDropZone>,
}

#[derive(Clone, Debug)]
struct SidebarDragState {
    panel_id: String,
    start_pos: Point,
    active: bool,
    target_index: Option<usize>,
}

struct WindowUi {
    focused_os: bool,
    modifiers: Modifiers,
    bar: BottomBar,
    notice: Option<String>,
    dirty_close: bool,
    close_after_save: bool,
    staged_transfer: Option<TransferId>,
    detached_from: Option<WindowId>,
    renaming_tab: Option<TabRenameState>,
    tab_drag: Option<TabDragState>,
    sidebar_drag: Option<SidebarDragState>,
    settings_open: bool,
    settings_tab: SettingsTab,
    custom_draft: CustomThemeDraft,
    palette: Option<PaletteState>,
    scan_id: u64,
    recent_tabs: VecDeque<TabId>,
    help_overlay: Option<HelpOverlay>,
    context_menu: Option<ContextMenuState>,
    cursor_pos: Point,
    window_size: IcedSize,
    preview_modal: Option<PreviewModalState>,
    modal_editor: Option<DocumentId>,
    sidebar_panel: String,
    sidebar_focused: bool,
    fullscreen: bool,
    browser: WorkspaceBrowserState,
    search: WorkspaceSearchState,
    search_cancel: Option<Arc<AtomicBool>>,
    git: GitPanelState,
    scripts: ScriptsPanelState,
    docker: DockerPanelState,
    ports: PortsPanelState,
    connections: ConnectionsPanelState,
    sftp_transfer_cancel: Option<Arc<AtomicBool>>,
    pending_osc_edit: Option<PendingOscEdit>,
}

impl WindowUi {
    fn new(palette: &ThemePalette, cwd: PathBuf) -> Self {
        Self {
            focused_os: true,
            modifiers: Modifiers::empty(),
            bar: BottomBar::None,
            notice: None,
            dirty_close: false,
            close_after_save: false,
            staged_transfer: None,
            detached_from: None,
            renaming_tab: None,
            tab_drag: None,
            sidebar_drag: None,
            settings_open: false,
            settings_tab: SettingsTab::Appearance,
            custom_draft: CustomThemeDraft::from_palette("custom-1", palette),
            palette: None,
            scan_id: 0,
            recent_tabs: VecDeque::new(),
            help_overlay: None,
            context_menu: None,
            cursor_pos: Point::ORIGIN,
            window_size: IcedSize::new(1000.0, 700.0),
            preview_modal: None,
            modal_editor: None,
            sidebar_panel: "workspace".to_owned(),
            sidebar_focused: false,
            fullscreen: false,
            browser: WorkspaceBrowserState::new(cwd),
            search: WorkspaceSearchState::default(),
            search_cancel: None,
            git: GitPanelState::default(),
            scripts: ScriptsPanelState::default(),
            docker: DockerPanelState::default(),
            ports: PortsPanelState::default(),
            connections: ConnectionsPanelState::default(),
            sftp_transfer_cancel: None,
            pending_osc_edit: None,
        }
    }
}

type FileSig = (bool, Option<SystemTime>, u64, u64);

fn file_meta_sig(path: &Path) -> FileSig {
    match fs::metadata(path) {
        Ok(m) => {
            #[cfg(unix)]
            let ino = std::os::unix::fs::MetadataExt::ino(&m);
            #[cfg(not(unix))]
            let ino = 0;
            (true, m.modified().ok(), m.len(), ino)
        }
        Err(_) => (false, None, 0, 0),
    }
}

pub(crate) fn display_home_path(path: &Path) -> String {
    if let Some(home) = std::env::home_dir()
        && let Ok(rel) = path.strip_prefix(&home)
    {
        return format!("~/{}", rel.display());
    }
    path.display().to_string()
}

fn spawn_config_watcher(path: PathBuf) -> async_channel::Receiver<()> {
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let mut last = file_meta_sig(&path);
        loop {
            std::thread::sleep(Duration::from_millis(250));
            if tx.is_closed() {
                return;
            }
            let cur = file_meta_sig(&path);
            if cur != last {
                last = cur;
                let _ = tx.try_send(());
            }
        }
    });
    rx
}

pub struct App {
    pub workspace: Workspace,
    settings_store: SettingsStore,
    session_store: SessionStore,
    history_store: HistoryStore,
    profile_store: ProfileStore,
    snippet_store: SnippetStore,
    clipboard_store: ClipboardStore,
    ssh_host_store: SshHostStore,
    host_key_store: HostKeyStore,
    tunnel_manager: TunnelManager,
    active_tunnels_cache: Vec<ActiveTunnelInfo>,
    sftp_manager: Arc<SftpManager>,
    temp_secrets: Arc<TemporarySecretStore>,
    keyring: Arc<dyn KeyringBackend>,
    runtime_path: PathBuf,
    docker_client: DockerClient,
    system_monitor: SystemMonitor,
    system_state: SystemPanelState,
    system_poll_scheduled: bool,
    install_mode: InstallMode,
    update_ui: UpdateUiState,
    history_sessions: Vec<HistorySession>,
    history_query: String,
    history_viewer: Option<HistoryViewerState>,
    history_error: Option<String>,
    history_seq: u64,
    pending_recovery: Option<RecoveryState>,
    state_path: PathBuf,
    palette: ThemePalette,
    keymap: KeyMap,
    recent_commands: Recents,
    recent_files: Recents,
    cursor_visible: bool,
    blink_scheduled: bool,
    config_watch: async_channel::Receiver<()>,
    max_active_override: Option<usize>,
    hibernation: HibernationPolicy,
    terminals: BTreeMap<SessionId, TerminalPane>,
    broadcast_tabs: BTreeSet<TabId>,
    editors: BTreeMap<DocumentId, EditorPane>,
    iced_to_win: BTreeMap<window::Id, WindowId>,
    win_to_iced: BTreeMap<WindowId, window::Id>,
    windows_ui: BTreeMap<WindowId, WindowUi>,
    transfer_staged: BTreeMap<TransferId, bool>,
    launch: Launch,
    close_on_exit: bool,
    font_size: f32,
    sidebar_width_drag: Option<f32>,
}

impl App {
    pub fn boot(cfg: BootConfig) -> (Self, Task<Message>) {
        let BootConfig {
            mut launch,
            edit_paths,
            close_on_exit,
            max_active_override,
            config_path,
            data_path,
            state_path,
            has_cli_override,
        } = cfg;
        if let Some(bin_dir) = install_native_e_helper(&state_path) {
            prepend_launch_path(&mut launch, &bin_dir);
        }
        let settings_store = SettingsStore::load_or_default(config_path.clone());
        let mut session_store = SessionStore::open(&data_path);
        let history_store = HistoryStore::open(&data_path);
        let profile_store = ProfileStore::open(&data_path);
        let snippet_store = SnippetStore::open(&data_path);
        let clipboard_store =
            ClipboardStore::open(&data_path, settings_store.current().clipboard_retention_max);
        let ssh_host_store = SshHostStore::open(&data_path);
        let host_key_store = HostKeyStore::new(&data_path);
        let sftp_manager = Arc::new(SftpManager::new());
        let temp_secrets = Arc::new(TemporarySecretStore::new());
        let keyring: Arc<dyn KeyringBackend> = default_keyring();
        let runtime_path = state_path.join("run");
        let _ = fs::create_dir_all(&runtime_path);
        let palette = settings_store.current().active_palette();
        let keymap = KeyMap::with_overrides(&settings_store.current().keybindings);
        let font_size = settings_store.current().font_size;
        let max_active =
            max_active_override.unwrap_or(settings_store.current().max_active_terminals);
        let blink_enabled = settings_store.current().cursor_blink;
        let sidebar_open = settings_store.current().sidebar_open;
        let config_watch = spawn_config_watcher(config_path);

        if has_cli_override && session_store.has_saved_session() {
            session_store.autosave_paused = true;
        }

        let history_error = history_store.stats().last_error;
        let install_mode = std::env::current_exe()
            .map(|p| detect_install_mode(&p))
            .unwrap_or_else(|_| InstallMode::Standalone {
                binary_path: PathBuf::from("vet"),
            });
        let update_ui = UpdateUiState {
            install_summary: install_mode.summary(),
            ..UpdateUiState::default()
        };
        let mut app = Self {
            workspace: Workspace::new(),
            settings_store,
            session_store,
            history_store,
            profile_store,
            snippet_store,
            clipboard_store,
            ssh_host_store,
            host_key_store,
            tunnel_manager: TunnelManager::new(),
            active_tunnels_cache: Vec::new(),
            sftp_manager,
            temp_secrets,
            keyring,
            runtime_path,
            docker_client: DockerClient::new(),
            system_monitor: SystemMonitor::new(),
            system_state: SystemPanelState::default(),
            system_poll_scheduled: false,
            install_mode,
            update_ui,
            history_sessions: Vec::new(),
            history_query: String::new(),
            history_viewer: None,
            history_error,
            history_seq: 0,
            pending_recovery: None,
            state_path,
            palette,
            keymap,
            recent_commands: Recents::new(20),
            recent_files: Recents::new(20),
            cursor_visible: true,
            blink_scheduled: blink_enabled,
            config_watch,
            max_active_override,
            hibernation: HibernationPolicy::new(max_active),
            terminals: BTreeMap::new(),
            broadcast_tabs: BTreeSet::new(),
            editors: BTreeMap::new(),
            iced_to_win: BTreeMap::new(),
            win_to_iced: BTreeMap::new(),
            windows_ui: BTreeMap::new(),
            transfer_staged: BTreeMap::new(),
            launch: launch.clone(),
            close_on_exit,
            font_size,
            sidebar_width_drag: None,
        };
        let win = app.workspace.open_window();
        let mut ui = WindowUi::new(&palette, launch.cwd.clone());
        if let Some(err) = app.settings_store.last_error() {
            ui.notice = Some(format!("Config error · {err}"));
        }
        app.windows_ui.insert(win, ui);

        let mut restored_tasks = Vec::new();
        let mut need_default_layout = true;
        if !has_cli_override && app.session_store.has_saved_session() {
            match app.session_store.load_session() {
                Ok(Some(snap)) => match app.restore_snapshot_staged(win, &snap, true) {
                    Ok(task) => {
                        restored_tasks.push(task);
                        need_default_layout = false;
                    }
                    Err(_) => {
                        // restore_snapshot_staged paused autosave and recorded pending_recovery.
                    }
                },
                Ok(None) => {}
                Err(err) => {
                    app.session_store.autosave_paused = true;
                    app.pending_recovery = Some(RecoveryState {
                        snapshot: None,
                        error: err,
                        from_disk: true,
                    });
                }
            }
        }

        if need_default_layout {
            let session_id = app.workspace.next_session_id();
            app.terminals.insert(session_id, TerminalPane::new(launch));
            let (_, term_pane) = app
                .workspace
                .open_tab(win, PaneKind::Terminal(session_id))
                .expect("initial terminal tab");

            let mut last_editor_pane = None;
            for path in edit_paths {
                match Document::open(&path) {
                    Ok(doc) => {
                        let doc_id = app.workspace.next_document_id();
                        app.editors.insert(doc_id, EditorPane::new(doc));
                        if let Ok(pane) = app.workspace.attach_pane(win, PaneKind::Editor(doc_id)) {
                            last_editor_pane = Some(pane);
                        }
                    }
                    Err(e) => {
                        if let Some(u) = app.windows_ui.get_mut(&win) {
                            u.notice = Some(format!("Open failed · {e}"));
                        }
                    }
                }
            }
            if let Some(pane) = last_editor_pane {
                app.workspace.focus_pane(win, pane);
            } else {
                app.workspace.focus_pane(win, term_pane);
            }
            app.reconcile_hibernation();
        }

        let (iced_id, open_task) = window::open(window_settings());
        app.iced_to_win.insert(iced_id, win);
        app.win_to_iced.insert(win, iced_id);
        let mut init_tasks = vec![
            open_task.map(|_| Message::WindowOpened),
            app.watch_config_task(),
        ];
        init_tasks.extend(restored_tasks);
        if blink_enabled {
            init_tasks.push(schedule_blink_tick());
        }
        if sidebar_open {
            app.sync_workspace_to_active_terminal(win);
            if !app.windows_ui[&win].browser.loaded {
                app.refresh_workspace_browser(win);
            }
        }
        (app, Task::batch(init_tasks))
    }

    fn active_tab_terminal_id(&self, win: WindowId) -> Option<SessionId> {
        if let Some(PaneKind::Terminal(sid)) = self.focused_pane(win).map(|p| p.kind)
            && self.terminals.contains_key(&sid)
        {
            return Some(sid);
        }
        let tab = self.workspace.window(win)?.active_tab()?;
        for pane in tab.panes() {
            if let PaneKind::Terminal(sid) = pane.kind
                && self.terminals.contains_key(&sid)
            {
                return Some(sid);
            }
        }
        None
    }

    fn active_window_cwd(&self, win: WindowId) -> PathBuf {
        if let Some(sid) = self.active_tab_terminal_id(win)
            && let Some(term) = self.terminals.get(&sid)
        {
            return Self::live_terminal_cwd(term);
        }
        if let Some(state) = self.workspace.window(win) {
            for pane in state.all_panes() {
                if let PaneKind::Terminal(sid) = pane.kind
                    && let Some(term) = self.terminals.get(&sid)
                {
                    return Self::live_terminal_cwd(term);
                }
            }
        }
        self.launch.cwd.clone()
    }

    fn sync_workspace_to_active_terminal(&mut self, win: WindowId) {
        let Some(sid) = self.active_tab_terminal_id(win) else {
            return;
        };
        let Some(term) = self.terminals.get(&sid) else {
            return;
        };
        let cwd = Self::live_terminal_cwd(term);
        self.sync_workspace_to_cwd(win, cwd);
    }

    fn sync_workspace_to_cwd(&mut self, win: WindowId, cwd: PathBuf) {
        if !cwd.is_dir() {
            return;
        }
        let target = fs::canonicalize(&cwd).unwrap_or(cwd);
        let (same_dir, loaded) = match self.windows_ui.get(&win) {
            Some(ui) => {
                let current = fs::canonicalize(&ui.browser.current)
                    .unwrap_or_else(|_| ui.browser.current.clone());
                (current == target, ui.browser.loaded)
            }
            None => return,
        };
        if same_dir && loaded {
            return;
        }
        if !same_dir {
            self.cancel_workspace_search(win);
            if let Some(ui) = self.windows_ui.get_mut(&win) {
                ui.browser.root = target.clone();
                ui.browser.current = target;
                ui.browser.preview = None;
                ui.search.outcome = None;
            }
        }
        self.refresh_workspace_browser(win);
    }

    fn navigate_active_terminal_to_dir(&mut self, win: WindowId, target: &Path) {
        let Some(sid) = self.active_tab_terminal_id(win) else {
            return;
        };
        let default_program = self.launch.program.clone();
        let Some(term) = self.terminals.get_mut(&sid) else {
            return;
        };
        if term.session.is_none() || !is_interactive_local_shell(&term.launch, &default_program) {
            return;
        }
        let current_cwd = Self::live_terminal_cwd(term);
        let canon_current = fs::canonicalize(&current_cwd).unwrap_or(current_cwd);
        let canon_target = fs::canonicalize(target).unwrap_or_else(|_| target.to_path_buf());
        if canon_current == canon_target {
            return;
        }
        let in_alt_screen = term.screen.term.mode().contains(TermMode::ALT_SCREEN);
        let has_foreground_job = term
            .session
            .as_ref()
            .and_then(Session::pid)
            .and_then(foreground_job)
            .is_some();
        if in_alt_screen || has_foreground_job {
            if let Some(ui) = self.windows_ui.get_mut(&win) {
                ui.notice = Some("Opened folder in Workspace · active terminal is busy".to_owned());
            }
            return;
        }
        if let Some(cmd) = format_cd_command(&term.launch.program, &canon_target) {
            term.send(cmd.into_bytes());
        }
    }

    fn refresh_workspace_browser(&mut self, win: WindowId) {
        let Some(ui) = self.windows_ui.get_mut(&win) else {
            return;
        };
        let root = ui.browser.root.clone();
        let current = ui.browser.current.clone();
        let show_hidden = ui.browser.show_hidden;
        match list_directory(&root, &current, show_hidden) {
            Ok(listing) => {
                ui.browser.root = listing.root;
                ui.browser.current = listing.current;
                ui.browser.rel_dir = listing.rel_dir;
                ui.browser.visible_entries = crate::chrome_ui::WORKSPACE_BATCH;
                ui.browser.entries = listing.entries;
                ui.browser.truncated = listing.truncated;
                ui.browser.loaded = true;
                ui.browser.error = None;
            }
            Err(err) => {
                ui.browser.error = Some(err);
            }
        }
    }

    fn cancel_workspace_search(&mut self, win: WindowId) {
        if let Some(ui) = self.windows_ui.get_mut(&win) {
            if let Some(flag) = ui.search_cancel.take() {
                flag.store(true, Ordering::Relaxed);
            }
            ui.search.searching = false;
        }
    }

    fn start_workspace_search(&mut self, win: WindowId) -> Task<Message> {
        let (root, opts, seq, cancel) = {
            let Some(ui) = self.windows_ui.get_mut(&win) else {
                return Task::none();
            };
            if let Some(prev) = ui.search_cancel.take() {
                prev.store(true, Ordering::Relaxed);
            }
            if ui.search.query.is_empty() {
                ui.search.searching = false;
                ui.search.outcome = None;
                return Task::none();
            }
            ui.search.seq = ui.search.seq.saturating_add(1);
            let seq = ui.search.seq;
            let cancel = Arc::new(AtomicBool::new(false));
            ui.search_cancel = Some(Arc::clone(&cancel));
            ui.search.searching = true;
            let opts = SearchOptions {
                query: ui.search.query.clone(),
                case_sensitive: ui.search.case_sensitive,
                whole_word: ui.search.whole_word,
                is_regex: ui.search.is_regex,
                ..SearchOptions::default()
            };
            (ui.browser.root.clone(), opts, seq, cancel)
        };
        Task::perform(
            async move {
                let (tx, rx) = async_channel::bounded(1);
                std::thread::spawn(move || {
                    let outcome = search_workspace(&root, &opts, &cancel);
                    let _ = tx.send_blocking(outcome);
                });
                rx.recv().await.unwrap_or(SearchOutcome::Cancelled)
            },
            move |outcome| Message::WorkspaceSearchFinished {
                window: win,
                seq,
                outcome,
            },
        )
    }

    fn refresh_git_panel(&mut self, win: WindowId) {
        let dir = self.active_window_cwd(win);
        let Some(ui) = self.windows_ui.get_mut(&win) else {
            return;
        };
        match git_status(&dir) {
            Ok(status) => {
                let root = status.repo_root.clone();
                ui.git.commits = git_log(&root, 40).unwrap_or_default();
                ui.git.branches = git_branches(&root).unwrap_or_default();
                ui.git.stashes = git_stash_list(&root).unwrap_or_default();
                ui.git.status = Some(status);
                ui.git.error = None;
            }
            Err(err) => {
                ui.git.status = None;
                ui.git.commits.clear();
                ui.git.branches.clear();
                ui.git.stashes.clear();
                ui.git.error = Some(err.to_string());
            }
        }
    }

    fn refresh_scripts_panel(&mut self, win: WindowId) {
        let dir = self.active_window_cwd(win);
        let tasks = discover_scripts(&dir);
        if let Some(ui) = self.windows_ui.get_mut(&win) {
            ui.scripts.tasks = tasks;
        }
    }

    fn refresh_connections_panel(&mut self, win: WindowId) {
        self.active_tunnels_cache = self.tunnel_manager.active_tunnels();
        let aliases = discover_ssh_config_aliases();
        let pids: Vec<u32> = self
            .terminals
            .values()
            .filter_map(|t| t.session.as_ref().and_then(Session::pid))
            .collect();
        let detected = detect_ssh_targets_for_pids(&pids);
        if let Some(ui) = self.windows_ui.get_mut(&win) {
            ui.connections.aliases = aliases;
            ui.connections.detected = detected;
        }
    }

    fn refresh_docker_panel(&mut self, win: WindowId) -> Task<Message> {
        if let Some(ui) = self.windows_ui.get_mut(&win) {
            ui.docker.loading = true;
            ui.docker.error = None;
        }
        let client = self.docker_client.clone();
        Task::perform(
            async move {
                let (tx, rx) = async_channel::bounded(1);
                std::thread::spawn(move || {
                    let containers = client.list_containers();
                    let images = client.list_images();
                    let _ = tx.send_blocking((containers, images));
                });
                rx.recv().await.unwrap_or_else(|_| {
                    (
                        Err(DockerError::CommandFailed(
                            "docker worker aborted".to_owned(),
                        )),
                        Err(DockerError::CommandFailed(
                            "docker worker aborted".to_owned(),
                        )),
                    )
                })
            },
            move |(containers, images)| Message::DockerLoaded {
                win,
                containers,
                images,
            },
        )
    }

    fn refresh_ports_panel(&mut self, win: WindowId) {
        let listeners = list_listening_ports();
        if let Some(ui) = self.windows_ui.get_mut(&win) {
            ui.ports.listeners = listeners;
            ui.ports.error = None;
        }
    }

    fn system_subscriber_count(&self) -> usize {
        if !self.settings_store.current().sidebar_open {
            return 0;
        }
        self.windows_ui
            .values()
            .filter(|u| u.sidebar_panel == "system")
            .count()
    }

    fn reconcile_system_polling(&mut self) -> Task<Message> {
        if self.system_subscriber_count() > 0 {
            self.system_state.polling_active = true;
            if self.system_state.snapshot.is_none() {
                self.system_state.snapshot = Some(self.system_monitor.sample());
            }
            if !self.system_poll_scheduled {
                self.system_poll_scheduled = true;
                return schedule_system_tick();
            }
        } else {
            self.system_state.polling_active = false;
            self.system_poll_scheduled = false;
        }
        Task::none()
    }

    fn resolve_alias_to_host(&self, win: WindowId, alias_name: &str) -> Option<SshHost> {
        let alias = self
            .windows_ui
            .get(&win)?
            .connections
            .aliases
            .iter()
            .find(|a| a.alias == alias_name)?;
        let default_user = std::env::var("USER")
            .or_else(|_| std::env::var("LOGNAME"))
            .unwrap_or_else(|_| "root".to_owned());
        Some(SshHost {
            id: format!("alias:{}", alias.alias),
            name: alias.alias.clone(),
            host: alias.effective_host().to_owned(),
            port: alias.port,
            username: alias.username.clone().unwrap_or(default_user),
            auth_type: if alias.identity_file.is_some() {
                SshAuthType::Key
            } else {
                SshAuthType::Agent
            },
            private_key_path: alias.identity_file.clone(),
            has_keyring_secret: false,
            tunnels: Vec::new(),
        })
    }

    fn begin_remote_connect(
        &mut self,
        win: WindowId,
        host: SshHost,
        alias: Option<String>,
        action: PendingConnectAction,
    ) -> Task<Message> {
        if let Some(ui) = self.windows_ui.get_mut(&win) {
            ui.connections.error = None;
            ui.connections.notice = None;
            ui.connections.pending_trust = None;
        }
        if let Err(err) = self.host_key_store.load_entries() {
            if let Some(ui) = self.windows_ui.get_mut(&win) {
                ui.connections.error = Some(err.to_string());
                ui.notice = Some(err.to_string());
            }
            return Task::none();
        }
        let keys = match probe_host_keys(&host.host, host.port) {
            Ok(k) => k,
            Err(err) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.connections.error = Some(err.to_string());
                    ui.notice = Some(err.to_string());
                }
                return Task::none();
            }
        };
        match self.host_key_store.verify_any(&host.host, host.port, &keys) {
            Ok(TrustDecision::Trusted { .. }) => match action {
                PendingConnectAction::InteractiveSsh => {
                    self.launch_ssh_terminal_tab(win, &host, alias.as_deref())
                }
                PendingConnectAction::SftpConnect => self.start_sftp_connect(win, host),
            },
            Ok(decision @ (TrustDecision::Unknown { .. } | TrustDecision::Changed { .. })) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    if matches!(decision, TrustDecision::Changed { .. }) {
                        ui.notice = Some(format!(
                            "Blocked connection to {}: host key changed!",
                            host.name
                        ));
                    } else {
                        ui.notice =
                            Some(format!("Verify SSH host key fingerprint for {}", host.name));
                    }
                    ui.connections.pending_trust = Some(PendingHostTrust {
                        host,
                        alias,
                        action,
                        decision,
                    });
                }
                Task::none()
            }
            Err(err) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.connections.error = Some(err.to_string());
                    ui.notice = Some(err.to_string());
                }
                Task::none()
            }
        }
    }

    fn launch_ssh_terminal_tab(
        &mut self,
        win: WindowId,
        host: &SshHost,
        alias: Option<&str>,
    ) -> Task<Message> {
        let home = std::env::home_dir();
        let args = if let Some(alias_name) = alias {
            build_alias_ssh_args(alias_name, self.host_key_store.path())
        } else {
            build_interactive_ssh_args(host, self.host_key_store.path(), home.as_deref())
        };
        let args = match args {
            Ok(a) => a,
            Err(err) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.connections.error = Some(err.clone());
                    ui.notice = Some(err);
                }
                return Task::none();
            }
        };
        let mut launch = self.launch.clone();
        launch.program = "ssh".into();
        launch.args = args.into_iter().map(Into::into).collect();
        let sid = self.workspace.next_session_id();
        self.terminals.insert(sid, TerminalPane::new(launch));
        if let Ok((tab_id, pane)) = self.workspace.open_tab(win, PaneKind::Terminal(sid)) {
            self.workspace
                .rename_tab(win, tab_id, Some(format!("SSH: {}", host.name)));
            self.workspace.focus_pane(win, pane);
        } else {
            self.terminals.remove(&sid);
        }
        self.reconcile_hibernation();
        self.sync_workspace_to_active_terminal(win);
        self.autosave_window(win);
        if let Some(ui) = self.windows_ui.get_mut(&win) {
            ui.connections.notice = Some(format!("Launched SSH session for {}", host.name));
            ui.notice = Some(format!("SSH connected · {}", host.display_target()));
        }
        Task::none()
    }

    fn resolve_host_secret(&self, host: &SshHost) -> Result<Option<SecretString>, String> {
        let kind = match host.auth_type {
            SshAuthType::Password => SecretKind::Password,
            SshAuthType::Key => SecretKind::Passphrase,
            SshAuthType::Agent => return Ok(None),
        };
        let fp = host.profile_fingerprint();
        match self.temp_secrets.take(&host.id, &fp, kind) {
            Ok(Some(secret)) => return Ok(Some(secret)),
            Ok(None) => {}
            Err(stale) => return Err(stale.to_string()),
        }
        if host.has_keyring_secret {
            match self.keyring.lookup(&host.id, kind) {
                Ok(secret) => return Ok(Some(secret)),
                Err(vet_remote::KeyringError::NotFound) => {}
                Err(err) => return Err(err.to_string()),
            }
        }
        Ok(None)
    }

    fn start_sftp_connect(&mut self, win: WindowId, host: SshHost) -> Task<Message> {
        let secret = match self.resolve_host_secret(&host) {
            Ok(s) => s,
            Err(err) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.connections.error = Some(err.clone());
                    ui.notice = Some(err);
                }
                return Task::none();
            }
        };
        let (seq, show_hidden) = if let Some(ui) = self.windows_ui.get_mut(&win) {
            ui.connections.seq = ui.connections.seq.wrapping_add(1);
            ui.connections.tab = ConnectionsTab::Sftp;
            ui.connections.sftp_loading = true;
            ui.connections.error = None;
            ui.connections.sftp_preview = None;
            (ui.connections.seq, ui.connections.sftp_show_hidden)
        } else {
            return Task::none();
        };

        let sftp = Arc::clone(&self.sftp_manager);
        let known_hosts = self.host_key_store.path().to_path_buf();
        let runtime_dir = self.runtime_path.clone();
        let home = std::env::home_dir();
        let host_clone = host.clone();
        Task::perform(
            async move {
                let (tx, rx) = async_channel::bounded(1);
                std::thread::spawn(move || {
                    let res = sftp
                        .ensure_connected(
                            &host_clone,
                            &known_hosts,
                            secret,
                            &runtime_dir,
                            home.as_deref(),
                        )
                        .and_then(|cid| {
                            let (_, rhome) = sftp.remote_home(&host_clone.id)?;
                            sftp.list_directory(&host_clone.id, Some(cid), &rhome, show_hidden)
                        })
                        .map_err(|e| e.to_string());
                    let _ = tx.send_blocking(res);
                });
                rx.recv()
                    .await
                    .unwrap_or_else(|_| Err("SFTP connect worker aborted".to_owned()))
            },
            move |result| Message::RemoteSftpDirLoaded {
                win,
                seq,
                host,
                result,
            },
        )
    }

    fn start_sftp_list_dir(&mut self, win: WindowId, target_dir: String) -> Task<Message> {
        let (host, conn_id, seq, show_hidden) = if let Some(ui) = self.windows_ui.get_mut(&win) {
            let Some(host) = ui.connections.active_sftp_host.clone() else {
                return Task::none();
            };
            let Some(conn_id) = ui.connections.active_sftp_connection_id else {
                return Task::none();
            };
            ui.connections.seq = ui.connections.seq.wrapping_add(1);
            ui.connections.sftp_loading = true;
            ui.connections.error = None;
            ui.connections.sftp_preview = None;
            (
                host,
                conn_id,
                ui.connections.seq,
                ui.connections.sftp_show_hidden,
            )
        } else {
            return Task::none();
        };
        let sftp = Arc::clone(&self.sftp_manager);
        let host_id = host.id.clone();
        Task::perform(
            async move {
                let (tx, rx) = async_channel::bounded(1);
                std::thread::spawn(move || {
                    let res = sftp
                        .list_directory(&host_id, Some(conn_id), &target_dir, show_hidden)
                        .map_err(|e| e.to_string());
                    let _ = tx.send_blocking(res);
                });
                rx.recv()
                    .await
                    .unwrap_or_else(|_| Err("SFTP listing worker aborted".to_owned()))
            },
            move |result| Message::RemoteSftpDirLoaded {
                win,
                seq,
                host,
                result,
            },
        )
    }

    fn start_sftp_upload(&mut self, win: WindowId, raw_local: &str) -> Task<Message> {
        let trimmed = raw_local.trim();
        if trimmed.is_empty() {
            if let Some(ui) = self.windows_ui.get_mut(&win)
                && let BottomBar::SftpUpload { error, .. } = &mut ui.bar
            {
                *error = Some("Enter a local file path to upload".to_owned());
            }
            return Task::none();
        }
        let local_path = {
            let p = Path::new(trimmed);
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                self.active_window_cwd(win).join(p)
            }
        };
        let Some(fname) = local_path.file_name().and_then(|n| n.to_str()) else {
            if let Some(ui) = self.windows_ui.get_mut(&win)
                && let BottomBar::SftpUpload { error, .. } = &mut ui.bar
            {
                *error = Some("Invalid local file path".to_owned());
            }
            return Task::none();
        };
        let (host_id, conn_id, remote_path, conflict, cancel) =
            if let Some(ui) = self.windows_ui.get_mut(&win) {
                let Some(host) = &ui.connections.active_sftp_host else {
                    return Task::none();
                };
                let Some(conn_id) = ui.connections.active_sftp_connection_id else {
                    return Task::none();
                };
                let cancel = Arc::new(AtomicBool::new(false));
                ui.sftp_transfer_cancel = Some(Arc::clone(&cancel));
                ui.connections.sftp_transferring = true;
                ui.connections.sftp_transfer_status = Some(format!("Uploading {fname}…"));
                ui.connections.error = None;
                ui.bar = BottomBar::None;
                (
                    host.id.clone(),
                    conn_id,
                    join_remote_path(&ui.connections.sftp_dir, fname),
                    ui.connections.sftp_conflict_policy,
                    cancel,
                )
            } else {
                return Task::none();
            };

        let sftp = Arc::clone(&self.sftp_manager);
        let label = format!("Uploaded {fname}");
        Task::perform(
            async move {
                let (tx, rx) = async_channel::bounded(1);
                std::thread::spawn(move || {
                    let res = sftp
                        .upload_file(
                            &host_id,
                            conn_id,
                            &local_path,
                            &remote_path,
                            conflict,
                            &cancel,
                            |_| {},
                        )
                        .map_err(|e| e.to_string());
                    let _ = tx.send_blocking(res);
                });
                rx.recv()
                    .await
                    .unwrap_or_else(|_| Err("SFTP upload worker aborted".to_owned()))
            },
            move |result| Message::RemoteSftpTransferDone { win, label, result },
        )
    }

    fn handle_osc_edit_request(&mut self, win: WindowId, sid: SessionId, req: OscEditRequest) {
        let session_cwd = self
            .terminals
            .get(&sid)
            .map(Self::live_terminal_cwd)
            .unwrap_or_else(|| self.launch.cwd.clone());
        let raw = Path::new(&req.raw_path);
        let candidate = if raw.is_absolute() {
            raw.to_path_buf()
        } else {
            session_cwd.join(raw)
        };
        let Ok(canon_path) = fs::canonicalize(&candidate) else {
            if let Some(ui) = self.windows_ui.get_mut(&win) {
                ui.notice = Some(format!(
                    "OSC edit skipped · missing {}",
                    display_home_path(&candidate)
                ));
            }
            return;
        };
        let Ok(meta) = fs::metadata(&canon_path) else {
            return;
        };
        if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
            if let Some(ui) = self.windows_ui.get_mut(&win) {
                ui.notice = Some("OSC edit skipped · not a valid <= 10 MiB file".to_owned());
            }
            return;
        }
        let canon_cwd = fs::canonicalize(&session_cwd).unwrap_or(session_cwd);
        let sensitive = is_sensitive_path(&canon_path);
        let outside_cwd = !canon_path.starts_with(&canon_cwd);
        if sensitive || outside_cwd {
            let reason = if sensitive {
                "sensitive path"
            } else {
                "outside current working directory"
            };
            if let Some(ui) = self.windows_ui.get_mut(&win) {
                ui.pending_osc_edit = Some(PendingOscEdit {
                    path: canon_path,
                    line: req.line,
                    col: req.col,
                    reason: reason.to_owned(),
                });
            }
            return;
        }
        let _ = self.open_file_at_line_col(
            win,
            &canon_path,
            req.line.unwrap_or(1),
            req.col.unwrap_or(1),
        );
    }

    fn open_file_at_line_col(
        &mut self,
        win: WindowId,
        path: &Path,
        line: usize,
        col: usize,
    ) -> Task<Message> {
        let path_str = path.display().to_string();
        match self.open_file_in_window(win, &path_str) {
            Ok((did, task)) => {
                if let Some(ed) = self.editors.get_mut(&did) {
                    let line_idx = line.saturating_sub(1);
                    let col_idx = col.saturating_sub(1);
                    let line_str = ed.doc.line(line_idx).unwrap_or("");
                    let byte_col = vet_editor::visual_col_to_byte(line_str, col_idx);
                    ed.doc.set_cursor(Position::new(line_idx, byte_col), false);
                    ed.doc.ensure_cursor_visible(ed.visible_lines);
                }
                task
            }
            Err(err) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.notice = Some(format!("Open failed · {err}"));
                }
                Task::none()
            }
        }
    }

    fn watch_config_task(&self) -> Task<Message> {
        let rx = self.config_watch.clone();
        Task::perform(
            async move {
                let _ = rx.recv().await;
            },
            |()| Message::ConfigFileChanged,
        )
    }

    pub fn theme(&self, _iced_id: window::Id) -> Theme {
        iced_theme(&self.palette)
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let any_modal = self.windows_ui.values().any(|u| {
            u.settings_open
                || u.help_overlay.is_some()
                || u.context_menu.is_some()
                || u.git.diff.is_some()
                || u.preview_modal.is_some()
        });
        let events = if any_modal {
            event::listen_with(|ev, _, win_id| match ev {
                iced::Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                    Some(Message::WindowModifiers(win_id, m))
                }
                iced::Event::Keyboard(keyboard::Event::KeyPressed {
                    key: Key::Named(Named::Escape),
                    ..
                }) => Some(Message::GlobalEscape),
                iced::Event::Mouse(mouse::Event::CursorMoved { position }) => {
                    Some(Message::WindowCursorMoved(win_id, position))
                }
                iced::Event::Window(window::Event::Resized(size)) => {
                    Some(Message::WindowResized(win_id, size))
                }
                _ => None,
            })
        } else {
            event::listen_with(|ev, _, win_id| match ev {
                iced::Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                    Some(Message::WindowModifiers(win_id, m))
                }
                iced::Event::Mouse(mouse::Event::CursorMoved { position }) => {
                    Some(Message::WindowCursorMoved(win_id, position))
                }
                iced::Event::Window(window::Event::Resized(size)) => {
                    Some(Message::WindowResized(win_id, size))
                }
                _ => None,
            })
        };
        Subscription::batch([
            window::close_requests().map(Message::WindowCloseRequested),
            window::close_events().map(Message::WindowClosed),
            events,
        ])
    }

    pub fn title(&self, iced_id: window::Id) -> String {
        let Some(&win) = self.iced_to_win.get(&iced_id) else {
            return WINDOW_TITLE.to_owned();
        };
        if self
            .windows_ui
            .get(&win)
            .is_some_and(|u| u.staged_transfer.is_some())
        {
            return format!("Pending Transfer — {WINDOW_TITLE}");
        }
        let Some(state) = self.workspace.window(win) else {
            return WINDOW_TITLE.to_owned();
        };
        let Some(pane) = state.focused_pane() else {
            return WINDOW_TITLE.to_owned();
        };
        match pane.kind {
            PaneKind::Terminal(sid) => {
                let title = self
                    .terminals
                    .get(&sid)
                    .map(|t| t.screen.title.as_str())
                    .unwrap_or("");
                if title.is_empty() {
                    WINDOW_TITLE.to_owned()
                } else {
                    format!("{title} — {WINDOW_TITLE}")
                }
            }
            PaneKind::Editor(did) => {
                if let Some(ed) = self.editors.get(&did) {
                    let dirty = if ed.doc.is_dirty() { "● " } else { "" };
                    format!("{dirty}{} — {WINDOW_TITLE}", ed.doc.title())
                } else {
                    WINDOW_TITLE.to_owned()
                }
            }
        }
    }

    fn apply_loaded_settings(&mut self) {
        let s = self.settings_store.current().clone();
        self.palette = s.active_palette();
        self.keymap = KeyMap::with_overrides(&s.keybindings);
        self.font_size = s.font_size;
        for term in self.terminals.values_mut() {
            term.screen.set_osc52_copy(s.osc52_copy);
        }
        self.clipboard_store
            .set_max_items(s.clipboard_retention_max);
        if self.max_active_override.is_none() {
            self.hibernation.set_max_active(s.max_active_terminals);
            self.reconcile_hibernation();
        }
        if !s.sidebar_open {
            for ui in self.windows_ui.values_mut() {
                ui.sidebar_focused = false;
            }
        }
    }

    fn persist_settings_mutation(&mut self, mutate: impl FnOnce(&mut vet_storage::AppSettings)) {
        let mut next = self.settings_store.current().clone();
        mutate(&mut next);
        match self.settings_store.save(&next) {
            Ok(()) => {
                self.apply_loaded_settings();
            }
            Err(err) => {
                for ui in self.windows_ui.values_mut() {
                    ui.notice = Some(format!("Config save failed · {err}"));
                }
            }
        }
    }

    fn reload_config(&mut self) {
        match self.settings_store.reload_if_changed() {
            ReloadOutcome::Unchanged => {}
            ReloadOutcome::Updated(_) => {
                self.apply_loaded_settings();
                for ui in self.windows_ui.values_mut() {
                    ui.notice = Some("Config reloaded".to_owned());
                }
            }
            ReloadOutcome::Failed(err) => {
                for ui in self.windows_ui.values_mut() {
                    ui.notice = Some(format!("Config error · {err}"));
                }
            }
        }
    }

    fn focused_pane(&self, win: WindowId) -> Option<vet_core::Pane> {
        self.workspace.window(win).and_then(|w| w.focused_pane())
    }

    fn on_tab_switched(&mut self, win: WindowId) {
        if let Some(ui) = self.windows_ui.get_mut(&win) {
            ui.sidebar_focused = false;
        }
        if let Some(PaneKind::Terminal(sid)) = self.focused_pane(win).map(|p| p.kind)
            && let Some(term) = self.terminals.get_mut(&sid)
        {
            term.unread_alert = None;
        }
        self.reconcile_hibernation();
        self.sync_workspace_to_active_terminal(win);
        self.autosave_window(win);
    }

    fn is_tab_broadcasting(&self, win: WindowId) -> bool {
        self.workspace
            .window(win)
            .and_then(|w| w.active_tab)
            .is_some_and(|tid| self.broadcast_tabs.contains(&tid))
    }

    fn tab_has_unread_alert(&self, tab: &TabState) -> bool {
        tab.root.panes().into_iter().any(|p| {
            matches!(p.kind, PaneKind::Terminal(sid) if self.terminals.get(&sid).is_some_and(|t| t.unread_alert.is_some()))
        })
    }

    fn send_terminal_input(&mut self, win: WindowId, sid: SessionId, bytes: Vec<u8>) {
        if self.is_tab_broadcasting(win)
            && let Some(tab) = self.workspace.window(win).and_then(|w| w.active_tab())
        {
            let targets: Vec<SessionId> = tab
                .root
                .panes()
                .into_iter()
                .filter_map(|p| match p.kind {
                    PaneKind::Terminal(id) => Some(id),
                    PaneKind::Editor(_) => None,
                })
                .collect();
            for target_sid in targets {
                self.hibernation.touch(target_sid);
                if let Some(term) = self.terminals.get_mut(&target_sid)
                    && term.session.is_some()
                {
                    term.type_bytes(bytes.clone());
                }
            }
            return;
        }
        if let Some(term) = self.terminals.get_mut(&sid) {
            term.type_bytes(bytes);
        }
    }

    fn reattach_target_window(&self, src_win: WindowId) -> Option<WindowId> {
        let is_valid_dst = |candidate: WindowId| -> bool {
            candidate != src_win
                && self.workspace.window(candidate).is_some()
                && self
                    .windows_ui
                    .get(&candidate)
                    .is_none_or(|ui| ui.staged_transfer.is_none())
        };
        if let Some(origin) = self
            .windows_ui
            .get(&src_win)
            .and_then(|ui| ui.detached_from)
            && is_valid_dst(origin)
        {
            return Some(origin);
        }
        self.workspace
            .window_ids()
            .into_iter()
            .find(|&candidate| is_valid_dst(candidate))
    }

    fn commit_rename_if_active(&mut self, win: WindowId) {
        if let Some(renaming) = self
            .windows_ui
            .get_mut(&win)
            .and_then(|ui| ui.renaming_tab.take())
        {
            let trimmed = renaming.draft.trim().to_owned();
            let next_label = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            };
            if self.workspace.rename_tab(win, renaming.tab_id, next_label) {
                self.autosave_window(win);
            }
        }
    }

    fn reorder_sidebar_panel_to_visible(&mut self, panel_id: &str, target_visible_idx: usize) {
        let panel_id = panel_id.to_owned();
        self.persist_settings_mutation(|s| {
            let visible: Vec<String> = s
                .sidebar_panels_order
                .iter()
                .filter(|id| !s.disabled_sidebar_panels.iter().any(|d| d == *id))
                .cloned()
                .collect();
            let Some(target_panel) = visible.get(target_visible_idx) else {
                return;
            };
            if target_panel == &panel_id {
                return;
            }
            let Some(from_idx) = s.sidebar_panels_order.iter().position(|p| p == &panel_id) else {
                return;
            };
            let Some(to_idx) = s
                .sidebar_panels_order
                .iter()
                .position(|p| p == target_panel)
            else {
                return;
            };
            if from_idx != to_idx {
                let item = s.sidebar_panels_order.remove(from_idx);
                s.sidebar_panels_order.insert(to_idx, item);
            }
        });
    }

    fn refresh_sidebar_panel(&mut self, win: WindowId, panel: &str) -> Task<Message> {
        match panel {
            "workspace" => self.refresh_workspace_browser(win),
            "git" => self.refresh_git_panel(win),
            "scripts" => self.refresh_scripts_panel(win),
            "docker" => return self.refresh_docker_panel(win),
            "ports" => self.refresh_ports_panel(win),
            "connections" => self.refresh_connections_panel(win),
            "history" => self.refresh_history_list(),
            _ => {}
        }
        Task::none()
    }

    fn step_sidebar_panel(&mut self, win: WindowId, delta: isize) -> Task<Message> {
        let settings = self.settings_store.current();
        let visible_panels: Vec<String> = settings
            .sidebar_panels_order
            .iter()
            .filter(|id| !settings.disabled_sidebar_panels.iter().any(|d| d == *id))
            .cloned()
            .collect();
        if visible_panels.is_empty() {
            return Task::none();
        }
        let current = self
            .windows_ui
            .get(&win)
            .map(|ui| ui.sidebar_panel.as_str())
            .unwrap_or("workspace");
        let idx = visible_panels
            .iter()
            .position(|p| p == current)
            .unwrap_or(0);
        let len = visible_panels.len() as isize;
        let next_idx = (idx as isize + delta).rem_euclid(len) as usize;
        let next_panel = visible_panels[next_idx].clone();
        self.update(Message::SelectSidebarPanel(win, next_panel))
    }

    fn reconcile_hibernation(&mut self) {
        // Tab changes, splits, closes and transfers all reconcile foreground sessions.
        for (&win, ui) in &mut self.windows_ui {
            if let Some(active) = self.workspace.window(win).and_then(|w| w.active_tab)
                && ui.recent_tabs.front() != Some(&active)
            {
                ui.recent_tabs.retain(|id| *id != active);
                ui.recent_tabs.push_front(active);
                ui.recent_tabs.truncate(64);
            }
        }
        let fg = self.workspace.foreground_sessions();
        for &sid in &fg {
            self.hibernation.touch(sid);
        }
        let states = self
            .hibernation
            .evaluate(self.terminals.keys().copied(), &fg);
        for (sid, next_state) in states {
            if let Some(term) = self.terminals.get_mut(&sid) {
                let was_hibernated = term.activity == ActivityState::Hibernated;
                term.activity = next_state;
                if was_hibernated && next_state != ActivityState::Hibernated {
                    term.flush_hibernated();
                }
            }
        }
    }

    fn hibernated_count(&self, win: WindowId) -> usize {
        let Some(state) = self.workspace.window(win) else {
            return 0;
        };
        state
            .all_panes()
            .into_iter()
            .filter(|p| match p.kind {
                PaneKind::Terminal(sid) => self
                    .terminals
                    .get(&sid)
                    .is_some_and(|t| t.activity == ActivityState::Hibernated),
                PaneKind::Editor(_) => false,
            })
            .count()
    }

    fn tab_has_dirty_docs(&self, tab: &TabState) -> bool {
        tab.panes().into_iter().any(|p| match p.kind {
            PaneKind::Editor(did) => self.editors.get(&did).is_some_and(|e| e.doc.is_dirty()),
            PaneKind::Terminal(_) => false,
        })
    }

    fn tab_is_hibernated(&self, tab: &TabState) -> bool {
        let mut saw_term = false;
        for pane in tab.panes() {
            if let PaneKind::Terminal(sid) = pane.kind {
                saw_term = true;
                if self
                    .terminals
                    .get(&sid)
                    .is_none_or(|t| t.activity != ActivityState::Hibernated)
                {
                    return false;
                }
            }
        }
        saw_term
    }

    fn window_has_dirty_docs(&self, win: WindowId) -> bool {
        let Some(state) = self.workspace.window(win) else {
            return false;
        };
        state.tabs.iter().any(|t| self.tab_has_dirty_docs(t))
    }

    fn begin_terminal_history(&mut self, sid: SessionId) {
        if !self.settings_store.current().history_logging_enabled
            || !self.history_store.is_available()
        {
            return;
        }
        let Some(term) = self.terminals.get_mut(&sid) else {
            return;
        };
        if term.history_id.is_some() {
            return;
        }
        self.history_seq = self.history_seq.saturating_add(1);
        let ts = now_epoch_ms();
        let hid = format!("hist-{ts}-{}", self.history_seq);
        let prog = term.launch.program.to_string_lossy().into_owned();
        let title = Path::new(&prog)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| prog.clone());
        let cwd = display_home_path(&term.launch.cwd);
        term.history_id = Some(hid.clone());
        self.history_store.start_session(hid, title, cwd, prog, ts);
    }

    fn close_terminal_history(&mut self, sid: SessionId) {
        if let Some(term) = self.terminals.get_mut(&sid)
            && let Some(hid) = term.history_id.take()
        {
            self.history_store.close_session(hid, now_epoch_ms());
        }
    }

    fn refresh_history_list(&mut self) {
        self.history_store.flush();
        let res = if self.history_query.trim().is_empty() {
            self.history_store.list_sessions(60)
        } else {
            self.history_store.search(&self.history_query, 60)
        };
        match res {
            Ok(list) => {
                self.history_sessions = list;
                self.history_error = None;
            }
            Err(err) => {
                self.history_error = Some(err);
            }
        }
    }

    fn cleanup_panes(&mut self, panes: Vec<vet_core::Pane>) {
        for pane in panes {
            match pane.kind {
                PaneKind::Terminal(sid) => {
                    self.close_terminal_history(sid);
                    self.terminals.remove(&sid);
                    self.hibernation.remove(sid);
                }
                PaneKind::Editor(did) => {
                    self.editors.remove(&did);
                }
            }
        }
    }

    fn live_terminal_cwd(term: &TerminalPane) -> PathBuf {
        term.process_cwd()
            .or_else(|| term.last_cwd.clone())
            .filter(|path| path.is_dir())
            .unwrap_or_else(|| term.launch.cwd.clone())
    }

    fn named_workspace_names(&self) -> Vec<String> {
        self.session_store
            .named_workspaces()
            .keys()
            .cloned()
            .collect()
    }

    fn snapshot_window(&self, win: WindowId) -> WorkspaceSnapshot {
        let Some(state) = self.workspace.window(win) else {
            return WorkspaceSnapshot::empty();
        };
        if state.tabs.is_empty() {
            return WorkspaceSnapshot::empty();
        }
        let mut tabs = Vec::with_capacity(state.tabs.len());
        let mut active_tab_index = None;
        for (idx, tab) in state.tabs.iter().enumerate() {
            if state.active_tab == Some(tab.id) {
                active_tab_index = Some(idx);
            }
            if let Some(root) = self.snapshot_node(&tab.root) {
                let focused_leaf = format!("pane-{}", tab.focused);
                tabs.push(SnapshotTab {
                    id: format!("tab-{}", tab.id),
                    label: tab.label.clone(),
                    root,
                    focused_leaf,
                });
            }
        }
        if !tabs.is_empty() && active_tab_index.is_none() {
            active_tab_index = Some(0);
        }
        WorkspaceSnapshot {
            schema_version: SESSION_SCHEMA_VERSION,
            tabs,
            active_tab_index,
        }
    }

    fn snapshot_node(&self, node: &SplitNode) -> Option<SnapshotNode> {
        match node {
            SplitNode::Leaf(pane) => {
                let id = format!("pane-{}", pane.id);
                match pane.kind {
                    PaneKind::Terminal(sid) => {
                        let term = self.terminals.get(&sid)?;
                        let cwd = Some(Self::live_terminal_cwd(term));
                        let same_default = term.launch.program == self.launch.program
                            && term.launch.args == self.launch.args;
                        let (program, args) = if same_default {
                            (None, Vec::new())
                        } else {
                            (
                                Some(term.launch.program.to_string_lossy().into_owned()),
                                term.launch
                                    .args
                                    .iter()
                                    .map(|a| a.to_string_lossy().into_owned())
                                    .collect(),
                            )
                        };
                        Some(SnapshotNode::Leaf {
                            id,
                            pane: SnapshotPane::Terminal { cwd, program, args },
                        })
                    }
                    PaneKind::Editor(did) => {
                        let ed = self.editors.get(&did)?;
                        let path = ed.doc.path()?.to_path_buf();
                        let (line, col) = ed.doc.cursor_line_col_1based();
                        Some(SnapshotNode::Leaf {
                            id,
                            pane: SnapshotPane::Editor {
                                path,
                                line: Some(line),
                                col: Some(col),
                            },
                        })
                    }
                }
            }
            SplitNode::Branch {
                direction,
                children,
                sizes,
            } => {
                let mut out_children = Vec::with_capacity(children.len());
                let mut out_sizes = Vec::with_capacity(sizes.len());
                for (child, &size) in children.iter().zip(sizes.iter()) {
                    if let Some(sn) = self.snapshot_node(child) {
                        out_children.push(sn);
                        out_sizes.push(size);
                    }
                }
                match out_children.len() {
                    0 => None,
                    1 => out_children.pop(),
                    _ => {
                        let sum: f32 = out_sizes.iter().sum();
                        if sum > 0.0 {
                            for s in &mut out_sizes {
                                *s /= sum;
                            }
                        }
                        Some(SnapshotNode::Branch {
                            direction: *direction,
                            children: out_children,
                            sizes: out_sizes,
                        })
                    }
                }
            }
        }
    }

    fn autosave_window(&self, win: WindowId) {
        if self.session_store.autosave_paused {
            return;
        }
        let snap = self.snapshot_window(win);
        self.session_store.autosave(&snap);
    }

    fn restore_snapshot_staged(
        &mut self,
        win: WindowId,
        snapshot: &WorkspaceSnapshot,
        from_disk: bool,
    ) -> Result<Task<Message>, String> {
        self.restore_snapshot_staged_inner(win, snapshot, from_disk, None, &mut |_| {})
    }

    fn restore_snapshot_staged_inner(
        &mut self,
        win: WindowId,
        snapshot: &WorkspaceSnapshot,
        from_disk: bool,
        fail_at_pty: Option<usize>,
        on_spawned_pid: &mut impl FnMut(Option<u32>),
    ) -> Result<Task<Message>, String> {
        if let Err(err) = snapshot.validate() {
            self.session_store.autosave_paused = true;
            self.pending_recovery = Some(RecoveryState {
                snapshot: Some(snapshot.clone()),
                error: err.clone(),
                from_disk,
            });
            return Err(err);
        }

        if snapshot.tabs.is_empty() {
            let old = self
                .workspace
                .replace_window_tabs(win, Vec::new(), None)
                .map_err(|e| e.to_string())?;
            self.cleanup_panes(old);
            self.reconcile_hibernation();
            self.pending_recovery = None;
            self.session_store.autosave_paused = false;
            return Ok(Task::none());
        }

        // Phase 1: stage ALL PTY spawns and editor loads before mutating any live window state.
        // If any step returns Err, `staged_terminals` drops immediately and reaps all staged PTYs.
        let mut staged_terminals: Vec<(SessionId, TerminalPane)> = Vec::new();
        let mut staged_editors: Vec<(DocumentId, EditorPane)> = Vec::new();
        let mut staged_tabs: Vec<TabState> = Vec::with_capacity(snapshot.tabs.len());
        let mut pty_index = 0usize;

        let stage_res: Result<(), String> = (|| {
            for snap_tab in &snapshot.tabs {
                let mut leaf_map: BTreeMap<String, PaneId> = BTreeMap::new();
                let root = self.stage_snapshot_node(
                    &snap_tab.root,
                    &mut staged_terminals,
                    &mut staged_editors,
                    &mut leaf_map,
                    &mut pty_index,
                    fail_at_pty,
                    on_spawned_pid,
                )?;
                let tab_id = self.workspace.next_tab_id();
                let focused = leaf_map
                    .get(&snap_tab.focused_leaf)
                    .copied()
                    .unwrap_or_else(|| root.first_pane().id);
                staged_tabs.push(TabState::from_parts(
                    tab_id,
                    snap_tab.label.clone(),
                    root,
                    focused,
                ));
            }
            Ok(())
        })();

        if let Err(err) = stage_res {
            drop(staged_terminals);
            drop(staged_editors);
            self.session_store.autosave_paused = true;
            self.pending_recovery = Some(RecoveryState {
                snapshot: Some(snapshot.clone()),
                error: err.clone(),
                from_disk,
            });
            return Err(err);
        }

        // Phase 2: commit atomically now that all staged PTYs and documents are ready.
        let active_tab_id = snapshot
            .active_tab_index
            .and_then(|idx| staged_tabs.get(idx).map(|t| t.id));
        let old_panes = match self
            .workspace
            .replace_window_tabs(win, staged_tabs, active_tab_id)
        {
            Ok(old) => old,
            Err(e) => {
                drop(staged_terminals);
                drop(staged_editors);
                let err = e.to_string();
                self.session_store.autosave_paused = true;
                self.pending_recovery = Some(RecoveryState {
                    snapshot: Some(snapshot.clone()),
                    error: err.clone(),
                    from_disk,
                });
                return Err(err);
            }
        };

        let mut tasks = Vec::with_capacity(staged_terminals.len());
        let log_enabled = self.settings_store.current().history_logging_enabled;
        for (sid, term) in staged_terminals {
            tasks.push(term.receive(sid));
            self.terminals.insert(sid, term);
            if log_enabled {
                self.begin_terminal_history(sid);
            }
        }
        for (did, ed) in staged_editors {
            self.editors.insert(did, ed);
        }
        self.cleanup_panes(old_panes);
        self.reconcile_hibernation();
        self.sync_workspace_to_active_terminal(win);
        self.pending_recovery = None;
        self.session_store.autosave_paused = false;
        Ok(Task::batch(tasks))
    }

    #[allow(clippy::too_many_arguments)]
    fn stage_snapshot_node(
        &mut self,
        node: &SnapshotNode,
        staged_terminals: &mut Vec<(SessionId, TerminalPane)>,
        staged_editors: &mut Vec<(DocumentId, EditorPane)>,
        leaf_map: &mut BTreeMap<String, PaneId>,
        pty_index: &mut usize,
        fail_at_pty: Option<usize>,
        on_spawned_pid: &mut impl FnMut(Option<u32>),
    ) -> Result<SplitNode, String> {
        match node {
            SnapshotNode::Leaf { id, pane } => match pane {
                SnapshotPane::Terminal { cwd, program, args } => {
                    let current_idx = *pty_index;
                    *pty_index += 1;
                    if fail_at_pty == Some(current_idx) {
                        return Err(format!(
                            "PTY creation failed for terminal #{}",
                            current_idx + 1
                        ));
                    }
                    let mut launch = self.launch.clone();
                    if let Some(dir) = cwd {
                        launch.cwd = dir.clone();
                    }
                    if let Some(prog) = program {
                        launch.program = prog.into();
                        launch.args = args.iter().map(Into::into).collect();
                    }
                    let default_size = Size::new(80, 24, 9, 20);
                    let session = Session::spawn(&launch, default_size).map_err(|e| {
                        let cwd_label = display_home_path(&launch.cwd);
                        if e.kind() == std::io::ErrorKind::NotADirectory {
                            format!("missing directory {cwd_label}")
                        } else {
                            format!(
                                "spawn '{}' in {cwd_label}: {}",
                                launch.program.to_string_lossy(),
                                e.kind()
                            )
                        }
                    })?;
                    on_spawned_pid(session.pid());
                    let sid = self.workspace.next_session_id();
                    let pid = self.workspace.next_pane_id();
                    staged_terminals.push((
                        sid,
                        TerminalPane::from_started(launch, default_size, session),
                    ));
                    leaf_map.insert(id.clone(), pid);
                    Ok(SplitNode::leaf(vet_core::Pane {
                        id: pid,
                        kind: PaneKind::Terminal(sid),
                    }))
                }
                SnapshotPane::Editor { path, line, col } => {
                    let mut doc = Document::open(path)
                        .map_err(|e| format!("open {}: {e}", display_home_path(path)))?;
                    if let Some(ln) = line {
                        let line_idx = ln.saturating_sub(1);
                        let col_idx = col.unwrap_or(1).saturating_sub(1);
                        let line_str = doc.line(line_idx).unwrap_or("");
                        let byte_col = vet_editor::visual_col_to_byte(line_str, col_idx);
                        doc.set_cursor(Position::new(line_idx, byte_col), false);
                        doc.ensure_cursor_visible(24);
                    }
                    let did = self.workspace.next_document_id();
                    let pid = self.workspace.next_pane_id();
                    staged_editors.push((did, EditorPane::new(doc)));
                    leaf_map.insert(id.clone(), pid);
                    Ok(SplitNode::leaf(vet_core::Pane {
                        id: pid,
                        kind: PaneKind::Editor(did),
                    }))
                }
            },
            SnapshotNode::Branch {
                direction,
                children,
                sizes,
            } => {
                let mut out_children = Vec::with_capacity(children.len());
                for child in children {
                    out_children.push(self.stage_snapshot_node(
                        child,
                        staged_terminals,
                        staged_editors,
                        leaf_map,
                        pty_index,
                        fail_at_pty,
                        on_spawned_pid,
                    )?);
                }
                Ok(SplitNode::Branch {
                    direction: *direction,
                    children: out_children,
                    sizes: sizes.clone(),
                })
            }
        }
    }

    fn close_window_now(&mut self, win: WindowId) -> Task<Message> {
        if self.workspace.window_count() == 1 {
            if !self.session_store.autosave_paused
                && self
                    .workspace
                    .window(win)
                    .is_some_and(|w| !w.tabs.is_empty())
            {
                let snap = self.snapshot_window(win);
                self.session_store.autosave(&snap);
            }
            let sids: Vec<SessionId> = self.terminals.keys().copied().collect();
            for sid in sids {
                self.close_terminal_history(sid);
            }
            self.session_store.flush();
            self.history_store.flush();
        }
        let iced_id = self.win_to_iced.remove(&win);
        if let Some(id) = iced_id {
            self.iced_to_win.remove(&id);
        }
        self.windows_ui.remove(&win);
        let _ = self.reconcile_system_polling();
        let effect = self.workspace.close_window(win);
        for cancelled in &effect.cancelled_transfers {
            self.transfer_staged.remove(&cancelled.id);
            if let Some(src_ui) = self.windows_ui.get_mut(&cancelled.source) {
                src_ui.notice = Some("Transfer cancelled — source intact".to_owned());
            }
        }
        for sid in effect.orphaned_sessions {
            self.terminals.remove(&sid);
            self.hibernation.remove(sid);
        }
        for did in effect.orphaned_documents {
            self.editors.remove(&did);
        }
        self.reconcile_hibernation();
        if self.workspace.window_count() == 0 {
            self.sftp_manager.disconnect_all();
            self.terminals.clear();
            self.editors.clear();
            return iced::exit();
        }
        if let Some(id) = iced_id {
            window::close(id)
        } else {
            Task::none()
        }
    }

    fn save_document(&mut self, doc_id: DocumentId) -> Task<Message> {
        let Some(ed) = self.editors.get_mut(&doc_id) else {
            return Task::none();
        };
        let remote_target = ed.remote.clone();
        match ed.doc.prepare_save() {
            Ok(payload) => {
                ed.notice = Some(if remote_target.is_some() {
                    "Saving remote file…".to_owned()
                } else {
                    "Saving…".to_owned()
                });
                if let Some(target) = remote_target {
                    let sftp = Arc::clone(&self.sftp_manager);
                    return Task::perform(
                        async move {
                            let (tx, rx) = async_channel::bounded(1);
                            std::thread::spawn(move || {
                                let res = sftp
                                    .write_file(
                                        &target.host_id,
                                        target.connection_id,
                                        &target.remote_path,
                                        &payload.bytes,
                                    )
                                    .map(|()| (payload.revision, payload.order))
                                    .map_err(|e| e.to_string());
                                let _ = tx.send_blocking(res);
                            });
                            rx.recv()
                                .await
                                .unwrap_or_else(|_| Err("remote save worker aborted".to_owned()))
                        },
                        move |result| Message::DocumentSaved {
                            doc: doc_id,
                            result,
                        },
                    );
                }
                Task::perform(
                    async move {
                        let (tx, rx) = async_channel::bounded(1);
                        std::thread::spawn(move || {
                            let res = write_save(&payload).map_err(|e| e.to_string());
                            let _ = tx.send_blocking(res);
                        });
                        rx.recv()
                            .await
                            .unwrap_or_else(|_| Err("save worker aborted".to_owned()))
                    },
                    move |result| Message::DocumentSaved {
                        doc: doc_id,
                        result,
                    },
                )
            }
            Err(e) => {
                ed.notice = Some(format!("Save failed · {e}"));
                Task::none()
            }
        }
    }

    fn open_document_in_new_window(
        &mut self,
        src_win: WindowId,
        doc_id: DocumentId,
        tab_label: Option<String>,
    ) -> Result<Task<Message>, String> {
        let dst_win = self.workspace.open_window();
        let (tab_id, pane_id) = match self.workspace.open_tab(dst_win, PaneKind::Editor(doc_id)) {
            Ok(pair) => pair,
            Err(err) => {
                let _ = self.workspace.close_window(dst_win);
                return Err(err.to_string());
            }
        };
        if let Some(lbl) = tab_label {
            self.workspace.rename_tab(dst_win, tab_id, Some(lbl));
        }
        self.workspace.focus_pane(dst_win, pane_id);
        let mut dst_ui = WindowUi::new(&self.palette, self.active_window_cwd(src_win));
        dst_ui.detached_from = Some(src_win);
        self.windows_ui.insert(dst_win, dst_ui);
        let (iced_id, open_task) = window::open(window_settings());
        self.iced_to_win.insert(iced_id, dst_win);
        self.win_to_iced.insert(dst_win, iced_id);
        self.reconcile_hibernation();
        Ok(open_task.map(Message::PreviewWindowOpened))
    }

    fn attach_existing_editor_with_mode(
        &mut self,
        win: WindowId,
        doc_id: DocumentId,
        tab_label: Option<String>,
        mode: EditorOpenMode,
    ) -> Result<Task<Message>, String> {
        match mode {
            EditorOpenMode::Split => {
                let pane = self
                    .workspace
                    .attach_pane(win, PaneKind::Editor(doc_id))
                    .map_err(|e| e.to_string())?;
                self.workspace.focus_pane(win, pane);
                self.on_tab_switched(win);
                Ok(Task::none())
            }
            EditorOpenMode::Tab => {
                let (tab_id, pane) = self
                    .workspace
                    .open_tab(win, PaneKind::Editor(doc_id))
                    .map_err(|e| e.to_string())?;
                if let Some(lbl) = tab_label {
                    self.workspace.rename_tab(win, tab_id, Some(lbl));
                }
                self.workspace.focus_pane(win, pane);
                self.on_tab_switched(win);
                Ok(Task::none())
            }
            EditorOpenMode::Modal => {
                if let Some(prev) = self
                    .windows_ui
                    .get_mut(&win)
                    .and_then(|ui| ui.modal_editor.replace(doc_id))
                    && prev != doc_id
                {
                    self.editors.remove(&prev);
                }
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.sidebar_focused = false;
                }
                Ok(Task::none())
            }
            EditorOpenMode::Window => self.open_document_in_new_window(win, doc_id, tab_label),
        }
    }

    fn open_history_preview(
        &mut self,
        win: WindowId,
        viewer: HistoryViewerState,
        mode: PreviewOpenMode,
    ) -> Task<Message> {
        let output = viewer.output();
        self.open_preview_with_mode(
            win,
            "History",
            viewer.title,
            output,
            viewer.page.has_more,
            mode,
        )
    }

    fn open_preview_with_mode(
        &mut self,
        win: WindowId,
        kind: &str,
        title: String,
        content: String,
        truncated: bool,
        mode: PreviewOpenMode,
    ) -> Task<Message> {
        match mode {
            PreviewOpenMode::Inline | PreviewOpenMode::Modal => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.preview_modal = Some(PreviewModalState {
                        kind: kind.to_owned(),
                        title,
                        content,
                        truncated,
                    });
                    ui.sidebar_focused = false;
                }
                Task::none()
            }
            PreviewOpenMode::Split | PreviewOpenMode::Tab | PreviewOpenMode::Window => {
                let doc = Document::from_text(None, &content, true);
                let doc_id = self.workspace.next_document_id();
                self.editors.insert(doc_id, EditorPane::new(doc));
                let tab_label = format!("{kind}: {title}");
                let ed_mode = match mode {
                    PreviewOpenMode::Split => EditorOpenMode::Split,
                    PreviewOpenMode::Tab => EditorOpenMode::Tab,
                    PreviewOpenMode::Window => EditorOpenMode::Window,
                    _ => unreachable!(),
                };
                match self.attach_existing_editor_with_mode(win, doc_id, Some(tab_label), ed_mode) {
                    Ok(task) => task,
                    Err(err) => {
                        self.editors.remove(&doc_id);
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some(format!("Preview open failed · {err}"));
                        }
                        Task::none()
                    }
                }
            }
        }
    }

    fn open_file_in_window(
        &mut self,
        win: WindowId,
        raw_path: &str,
    ) -> Result<(DocumentId, Task<Message>), String> {
        let trimmed = raw_path.trim();
        if trimmed.is_empty() {
            return Err("Enter a file path".to_owned());
        }
        let candidate = Path::new(trimmed);
        let resolved = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            self.launch.cwd.join(candidate)
        };
        self.open_local_file(win, &resolved)
    }

    fn open_local_file(
        &mut self,
        win: WindowId,
        path: &Path,
    ) -> Result<(DocumentId, Task<Message>), String> {
        let doc = Document::open(path).map_err(|e| e.to_string())?;
        let doc_id = self.workspace.next_document_id();
        self.editors.insert(doc_id, EditorPane::new(doc));
        let mode = self.settings_store.current().editor_mode;
        match self.attach_existing_editor_with_mode(win, doc_id, None, mode) {
            Ok(task) => {
                if let Ok(full) = std::path::absolute(path) {
                    self.recent_files
                        .record(full.to_string_lossy().into_owned());
                }
                Ok((doc_id, task))
            }
            Err(err) => {
                self.editors.remove(&doc_id);
                Err(err)
            }
        }
    }

    fn run_find(&mut self, win: WindowId, back: bool, reset: bool) {
        let query = match self.windows_ui.get(&win).map(|u| &u.bar) {
            Some(BottomBar::Find { query, .. }) => query.clone(),
            _ => return,
        };
        let err = match self.focused_pane(win).map(|p| p.kind) {
            Some(PaneKind::Terminal(sid)) => self.terminals.get_mut(&sid).and_then(|t| {
                if reset {
                    t.screen.found = None;
                }
                t.screen.find(&query, back).err()
            }),
            Some(PaneKind::Editor(did)) => self.editors.get_mut(&did).and_then(|e| {
                if query.is_empty() {
                    None
                } else if e.doc.find(&query, back) {
                    e.doc.ensure_cursor_visible(e.visible_lines);
                    None
                } else {
                    Some("No matches".to_owned())
                }
            }),
            None => None,
        };
        if let Some(ui) = self.windows_ui.get_mut(&win)
            && let BottomBar::Find { error, .. } = &mut ui.bar
        {
            *error = err;
        }
    }

    fn edit_bottom_bar(&mut self, win: WindowId, edit: BarEdit<'_>) -> bool {
        let Some(ui) = self.windows_ui.get_mut(&win) else {
            return false;
        };
        ui.bar.edit(edit);
        match &ui.bar {
            BottomBar::None => return false,
            BottomBar::Find { .. } => self.run_find(win, false, true),
            BottomBar::SearchHistory { query } => {
                self.history_query.clone_from(query);
                self.refresh_history_list();
            }
            BottomBar::WorkspaceSearch { query } => ui.search.query.clone_from(query),
            _ => {}
        }
        true
    }

    fn insert_text(&mut self, win: WindowId, content: &str, is_paste: bool) {
        if self.edit_bottom_bar(win, BarEdit::Insert(content)) {
            return;
        }

        let Some(pane) = self.focused_pane(win) else {
            return;
        };
        match pane.kind {
            PaneKind::Terminal(sid) => {
                if !self.workspace.is_session_owner(win, sid) {
                    return;
                }
                self.hibernation.touch(sid);
                let bytes = if is_paste {
                    let bracketed = self
                        .terminals
                        .get(&sid)
                        .is_some_and(|t| t.screen.term.mode().contains(TermMode::BRACKETED_PASTE));
                    input::paste(content, bracketed)
                } else {
                    content.as_bytes().to_vec()
                };
                self.send_terminal_input(win, sid, bytes);
            }
            PaneKind::Editor(did) => {
                if !self.workspace.is_document_owner(win, did) {
                    return;
                }
                if let Some(ed) = self.editors.get_mut(&did) {
                    ed.doc.insert_text(content);
                    ed.doc.ensure_cursor_visible(ed.visible_lines);
                    ed.notice = None;
                }
            }
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::WindowOpened => {}
            Message::ConfigFileChanged => {
                self.reload_config();
                let mut tasks = vec![self.watch_config_task()];
                if self.settings_store.current().cursor_blink && !self.blink_scheduled {
                    self.blink_scheduled = true;
                    tasks.push(schedule_blink_tick());
                }
                if self.settings_store.current().sidebar_open {
                    let wins = self.workspace.window_ids();
                    for w in wins {
                        self.refresh_workspace_browser(w);
                    }
                }
                return Task::batch(tasks);
            }
            Message::ReloadConfigNow => {
                self.reload_config();
            }
            Message::Ignore => {}
            Message::TogglePalette(win, mode) => {
                if let Some(pal) = self
                    .windows_ui
                    .get_mut(&win)
                    .and_then(|u| u.palette.as_mut())
                {
                    if pal.effective_mode_and_query().0 == mode {
                        return Task::none();
                    }
                    if pal.mode == mode {
                        pal.query.clear();
                        pal.selected = 0;
                        return Task::none();
                    }
                }
                return self.open_palette(win, mode);
            }
            Message::PaletteClear(win) => {
                if let Some(pal) = self
                    .windows_ui
                    .get_mut(&win)
                    .and_then(|u| u.palette.as_mut())
                {
                    pal.query.clear();
                    pal.selected = 0;
                }
            }
            Message::PaletteMove(win, movement) => {
                let count = self.palette_items_for(win).len();
                if let Some(ui) = self.windows_ui.get_mut(&win)
                    && let Some(pal) = &mut ui.palette
                {
                    pal.navigate(
                        movement,
                        count,
                        palette_page_size(ui.window_size.height, pal.effective_mode_and_query().0),
                    );
                }
            }
            Message::PaletteClose(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.palette = None;
                }
            }
            Message::PaletteFilesScanned(win, scan_id, root, files) => {
                if let Some(ui) = self.windows_ui.get_mut(&win)
                    && ui.scan_id == scan_id
                    && let Some(pal) = &mut ui.palette
                    && pal.mode == PaletteMode::Files
                {
                    pal.root = Some(root);
                    pal.files = files;
                    pal.scanning = false;
                }
            }
            Message::PaletteExecute(win, idx) => {
                let items = self.palette_items_for(win);
                let Some(item) = items.get(idx).cloned() else {
                    return Task::none();
                };
                let palette = self
                    .windows_ui
                    .get_mut(&win)
                    .and_then(|ui| ui.palette.take());
                match item {
                    PaletteItem::Command { command, .. } => {
                        self.recent_commands.record(command.action_id());
                        return self.execute_command(win, command);
                    }
                    PaletteItem::Pane(pane) => {
                        if self.workspace.focus_pane(win, pane.id) {
                            self.on_tab_switched(win);
                        }
                    }
                    PaletteItem::File { rel_path, .. } => {
                        let Some(root) = palette.and_then(|pal| pal.root) else {
                            return Task::none();
                        };
                        let path = root.join(rel_path);
                        match self.open_local_file(win, &path) {
                            Ok((_, task)) => return task,
                            Err(err) => {
                                if let Some(ui) = self.windows_ui.get_mut(&win) {
                                    ui.notice = Some(format!("Open failed · {err}"));
                                }
                            }
                        }
                    }
                }
            }
            Message::GlobalEscape => {
                for ui in self.windows_ui.values_mut() {
                    if ui.focused_os
                        && (ui.settings_open
                            || ui.help_overlay.is_some()
                            || ui.context_menu.is_some()
                            || ui.git.diff.is_some()
                            || ui.preview_modal.is_some())
                    {
                        ui.settings_open = false;
                        ui.help_overlay = None;
                        ui.context_menu = None;
                        ui.git.diff = None;
                        ui.preview_modal = None;
                        return Task::none();
                    }
                }
                for ui in self.windows_ui.values_mut() {
                    ui.settings_open = false;
                    ui.help_overlay = None;
                    ui.context_menu = None;
                    ui.git.diff = None;
                    ui.preview_modal = None;
                }
            }
            Message::ActivateLink(win, target) => match target {
                LinkTarget::FilePath { path, line, col } => {
                    let path_str = path.display().to_string();
                    match self.open_file_in_window(win, &path_str) {
                        Ok((did, task)) => {
                            if let Some(ed) = self.editors.get_mut(&did)
                                && let Some(ln) = line
                            {
                                let line_idx = ln.saturating_sub(1);
                                let col_idx = col.unwrap_or(1).saturating_sub(1);
                                let line_str = ed.doc.line(line_idx).unwrap_or("");
                                let byte_col = vet_editor::visual_col_to_byte(line_str, col_idx);
                                ed.doc.set_cursor(Position::new(line_idx, byte_col), false);
                                ed.doc.ensure_cursor_visible(ed.visible_lines);
                            }
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.notice = Some(format!("Opened {}", display_home_path(&path)));
                            }
                            return task;
                        }
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.notice = Some(format!("Link open failed · {err}"));
                            }
                        }
                    }
                }
                LinkTarget::Url(url) => {
                    // Explicit user activation only; pass validated http(s) URL directly without a shell.
                    if let Some(safe) = vet_terminal::validate_safe_url(&url) {
                        spawn_external_url(safe.clone());
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some(format!("Opened {safe}"));
                        }
                    }
                }
            },
            Message::WindowModifiers(iced_id, modifiers) => {
                if let Some(&win) = self.iced_to_win.get(&iced_id)
                    && let Some(ui) = self.windows_ui.get_mut(&win)
                {
                    ui.modifiers = modifiers;
                }
            }
            Message::ToggleCursorBlink => {
                let next_blink = !self.settings_store.current().cursor_blink;
                self.persist_settings_mutation(|s| s.cursor_blink = next_blink);
                self.cursor_visible = true;
                if next_blink && !self.blink_scheduled {
                    self.blink_scheduled = true;
                    return schedule_blink_tick();
                }
            }
            Message::ToggleOsc52Copy => {
                let next = !self.settings_store.current().osc52_copy;
                self.persist_settings_mutation(|s| s.osc52_copy = next);
            }
            Message::ToggleTerminalNotifications => {
                let next = !self.settings_store.current().terminal_notifications;
                self.persist_settings_mutation(|s| s.terminal_notifications = next);
            }
            Message::ToggleEditorWordWrap => {
                let next = !self.settings_store.current().editor_word_wrap;
                self.persist_settings_mutation(|s| s.editor_word_wrap = next);
            }
            Message::ToggleBroadcastInput(win) => {
                if let Some(tid) = self.workspace.window(win).and_then(|w| w.active_tab) {
                    let active = if self.broadcast_tabs.contains(&tid) {
                        self.broadcast_tabs.remove(&tid);
                        false
                    } else {
                        self.broadcast_tabs.insert(tid);
                        true
                    };
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.notice = Some(if active {
                            "Broadcast input ON (typing sends to all terminal splits in this tab)"
                                .to_owned()
                        } else {
                            "Broadcast input OFF".to_owned()
                        });
                    }
                }
            }
            Message::CopyLastCommandOutput(win) => {
                if let Some(PaneKind::Terminal(sid)) = self.focused_pane(win).map(|p| p.kind)
                    && let Some(term) = self.terminals.get(&sid)
                {
                    if let Some(output) = term.screen.last_command_output() {
                        let _ = self.clipboard_store.capture(&output);
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some(format!(
                                "Copied last command output ({} bytes)",
                                output.len()
                            ));
                        }
                        return clipboard::write(output);
                    } else if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.notice =
                            Some("No OSC 133 command output recorded in this pane".to_owned());
                    }
                }
            }
            Message::GoToLinePrompt(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.bar = BottomBar::GoToLine {
                        input: String::new(),
                        error: None,
                    };
                }
            }
            Message::BlinkTick => {
                if self.settings_store.current().cursor_blink {
                    self.cursor_visible = !self.cursor_visible;
                    return schedule_blink_tick();
                }
                self.blink_scheduled = false;
                self.cursor_visible = true;
            }
            Message::SetTabBarPosition(pos) => {
                self.persist_settings_mutation(|s| s.tab_bar_position = pos);
            }
            Message::SetPreviewOpenMode(mode) => {
                self.persist_settings_mutation(|s| s.preview_mode = mode);
            }
            Message::SetEditorOpenMode(mode) => {
                self.persist_settings_mutation(|s| s.editor_mode = mode);
            }
            Message::PreviewClipboardItem(win, entry_id) => {
                if let Some(text) = self
                    .clipboard_store
                    .entries()
                    .iter()
                    .find(|e| e.id == entry_id)
                    .map(|e| e.text.clone())
                {
                    let title = text
                        .lines()
                        .next()
                        .unwrap_or("Clipboard")
                        .trim()
                        .chars()
                        .take(28)
                        .collect::<String>();
                    let title = if title.is_empty() {
                        "Item".to_owned()
                    } else {
                        title
                    };
                    let mode = self.settings_store.current().preview_mode;
                    return self.open_preview_with_mode(win, "Clipboard", title, text, false, mode);
                }
            }
            Message::ClosePreviewModal(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.preview_modal = None;
                }
            }
            Message::PromotePreviewModal(win, mode) => {
                if let Some(modal) = self
                    .windows_ui
                    .get_mut(&win)
                    .and_then(|ui| ui.preview_modal.take())
                {
                    return self.open_preview_with_mode(
                        win,
                        &modal.kind,
                        modal.title,
                        modal.content,
                        modal.truncated,
                        mode,
                    );
                }
            }
            Message::CopyPreviewModal(win) => {
                if let Some(content) = self
                    .windows_ui
                    .get(&win)
                    .and_then(|ui| ui.preview_modal.as_ref().map(|m| m.content.clone()))
                {
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.notice = Some("Copied preview to clipboard".to_owned());
                    }
                    return clipboard::write(content);
                }
            }
            Message::PromoteDiffOverlay(win, mode) => {
                if let Some(diff) = self
                    .windows_ui
                    .get_mut(&win)
                    .and_then(|ui| ui.git.diff.take())
                {
                    let content = format_git_diff_text(&diff);
                    return self.open_preview_with_mode(
                        win,
                        "Diff",
                        diff.path,
                        content,
                        diff.truncated,
                        mode,
                    );
                }
            }
            Message::PromoteHistoryViewer(win, mode) => {
                if let Some(viewer) = self.history_viewer.take() {
                    return self.open_history_preview(win, viewer, mode);
                }
            }
            Message::CloseModalEditor(win) => {
                if let Some(did) = self
                    .windows_ui
                    .get_mut(&win)
                    .and_then(|ui| ui.modal_editor.take())
                {
                    self.editors.remove(&did);
                }
            }
            Message::PromoteModalEditor(win, mode) => {
                if let Some(did) = self
                    .windows_ui
                    .get_mut(&win)
                    .and_then(|ui| ui.modal_editor.take())
                {
                    match self.attach_existing_editor_with_mode(win, did, None, mode) {
                        Ok(task) => return task,
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.modal_editor = Some(did);
                                ui.notice = Some(format!("Promote failed · {err}"));
                            }
                        }
                    }
                }
            }
            Message::PreviewWindowOpened(iced_id) => {
                return window::gain_focus(iced_id);
            }
            Message::ToggleSidebar => {
                let next_open = !self.settings_store.current().sidebar_open;
                self.persist_settings_mutation(|s| s.sidebar_open = next_open);
                let wins = self.workspace.window_ids();
                let mut tasks = Vec::new();
                for w in wins {
                    if let Some(ui) = self.windows_ui.get_mut(&w) {
                        ui.sidebar_focused = next_open;
                    }
                    if next_open {
                        let active_panel = self
                            .windows_ui
                            .get(&w)
                            .map(|ui| ui.sidebar_panel.clone())
                            .unwrap_or_else(|| "workspace".to_owned());
                        tasks.push(self.refresh_sidebar_panel(w, &active_panel));
                    }
                }
                tasks.push(self.reconcile_system_polling());
                return Task::batch(tasks);
            }
            Message::ToggleSidebarPlacement => {
                let next = match self.settings_store.current().sidebar_placement {
                    SidebarPlacement::Left => SidebarPlacement::Right,
                    SidebarPlacement::Right => SidebarPlacement::Left,
                };
                self.persist_settings_mutation(|s| s.sidebar_placement = next);
            }
            Message::SelectSidebarPanel(win, panel) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.sidebar_panel = panel.clone();
                    ui.sidebar_focused = self.settings_store.current().sidebar_open;
                }
                let refresh = self.refresh_sidebar_panel(win, &panel);
                let poll = self.reconcile_system_polling();
                return Task::batch([refresh, poll]);
            }
            Message::MoveSidebarPanel(panel, delta) => {
                self.persist_settings_mutation(|s| {
                    if let Some(idx) = s.sidebar_panels_order.iter().position(|p| p == &panel) {
                        let len = s.sidebar_panels_order.len();
                        let target = (idx as isize + delta).clamp(0, len as isize - 1) as usize;
                        if idx != target {
                            let item = s.sidebar_panels_order.remove(idx);
                            s.sidebar_panels_order.insert(target, item);
                        }
                    }
                });
            }
            Message::SidebarDragPress(win, panel, pos) => {
                self.commit_rename_if_active(win);
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.sidebar_drag = Some(SidebarDragState {
                        panel_id: panel.clone(),
                        start_pos: pos,
                        active: false,
                        target_index: None,
                    });
                }
                return self.update(Message::SelectSidebarPanel(win, panel));
            }
            Message::SidebarDragHover(win, idx, _pos) => {
                if let Some(ui) = self.windows_ui.get_mut(&win)
                    && let Some(drag) = &mut ui.sidebar_drag
                {
                    drag.active = true;
                    drag.target_index = Some(idx);
                }
            }
            Message::SidebarDragEnd(win) => {
                if let Some(drag) = self
                    .windows_ui
                    .get_mut(&win)
                    .and_then(|ui| ui.sidebar_drag.take())
                    && drag.active
                    && let Some(target_idx) = drag.target_index
                {
                    self.reorder_sidebar_panel_to_visible(&drag.panel_id, target_idx);
                }
            }
            Message::SidebarResizeDelta(delta) => {
                let current = self
                    .sidebar_width_drag
                    .unwrap_or_else(|| f32::from(self.settings_store.current().sidebar_width));
                self.sidebar_width_drag = Some((current + delta).clamp(200.0, 600.0));
            }
            Message::SidebarResizeCommit => {
                if let Some(width) = self.sidebar_width_drag.take() {
                    let clamped = (width.round() as u16).clamp(200, 600);
                    if clamped != self.settings_store.current().sidebar_width {
                        self.persist_settings_mutation(|s| s.sidebar_width = clamped);
                    }
                }
            }
            Message::SidebarResizeReset => {
                self.sidebar_width_drag = None;
                let default_width = vet_storage::AppSettings::default().sidebar_width;
                if self.settings_store.current().sidebar_width != default_width {
                    self.persist_settings_mutation(|s| s.sidebar_width = default_width);
                }
            }
            Message::WorkspaceEnterDir(win, path) => {
                let listing = self
                    .windows_ui
                    .get(&win)
                    .map(|ui| list_directory(&ui.browser.root, &path, ui.browser.show_hidden));
                match listing {
                    Some(Ok(listing)) => {
                        let target = listing.current.clone();
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.browser.root = listing.root;
                            ui.browser.current = listing.current;
                            ui.browser.rel_dir = listing.rel_dir;
                            ui.browser.visible_entries = crate::chrome_ui::WORKSPACE_BATCH;
                            ui.browser.entries = listing.entries;
                            ui.browser.truncated = listing.truncated;
                            ui.browser.loaded = true;
                            ui.browser.preview = None;
                            ui.browser.error = None;
                        }
                        self.navigate_active_terminal_to_dir(win, &target);
                    }
                    Some(Err(err)) => {
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.browser.error = Some(err);
                        }
                    }
                    None => {}
                }
            }
            Message::WorkspaceGoUp(win) => {
                let step = self.windows_ui.get(&win).and_then(|ui| {
                    let parent = ui.browser.current.parent()?.to_path_buf();
                    let widening = !parent.starts_with(&ui.browser.root);
                    let next_root = if widening {
                        parent.clone()
                    } else {
                        ui.browser.root.clone()
                    };
                    Some((next_root, parent, widening, ui.browser.show_hidden))
                });
                if let Some((next_root, parent, widening, show_hidden)) = step {
                    match list_directory(&next_root, &parent, show_hidden) {
                        Ok(listing) => {
                            let target = listing.current.clone();
                            if widening {
                                self.cancel_workspace_search(win);
                            }
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.browser.root = listing.root;
                                ui.browser.current = listing.current;
                                ui.browser.rel_dir = listing.rel_dir;
                                ui.browser.visible_entries = crate::chrome_ui::WORKSPACE_BATCH;
                                ui.browser.entries = listing.entries;
                                ui.browser.truncated = listing.truncated;
                                ui.browser.loaded = true;
                                ui.browser.preview = None;
                                ui.browser.error = None;
                                if widening {
                                    ui.search.outcome = None;
                                }
                            }
                            self.navigate_active_terminal_to_dir(win, &target);
                        }
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.browser.error = Some(err);
                            }
                        }
                    }
                }
            }
            Message::WorkspaceFollowCwd(win) => {
                let cwd = self.active_window_cwd(win);
                self.cancel_workspace_search(win);
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.browser.root = cwd.clone();
                    ui.browser.current = cwd;
                    ui.browser.preview = None;
                    ui.search.outcome = None;
                }
                self.refresh_workspace_browser(win);
            }
            Message::WorkspaceShowMore(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    let browser = &mut ui.browser;
                    browser.visible_entries = (browser.visible_entries
                        + crate::chrome_ui::WORKSPACE_BATCH)
                        .min(browser.entries.len());
                }
            }
            Message::WorkspaceToggleHidden(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.browser.show_hidden = !ui.browser.show_hidden;
                }
                self.refresh_workspace_browser(win);
            }
            Message::WorkspacePreviewFile(win, path) => {
                let root = self.windows_ui.get(&win).map(|ui| ui.browser.root.clone());
                if let Some(root) = root {
                    match preview_file(&root, &path, 16 * 1024) {
                        Ok(prev) => {
                            let mode = self.settings_store.current().preview_mode;
                            if mode == PreviewOpenMode::Inline {
                                if let Some(ui) = self.windows_ui.get_mut(&win) {
                                    ui.browser.preview = Some(prev);
                                    ui.browser.error = None;
                                }
                            } else {
                                if let Some(ui) = self.windows_ui.get_mut(&win) {
                                    ui.browser.error = None;
                                }
                                let title = path
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("file")
                                    .to_owned();
                                return self.open_preview_with_mode(
                                    win,
                                    "Preview",
                                    title,
                                    prev.text,
                                    prev.truncated,
                                    mode,
                                );
                            }
                        }
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.browser.error = Some(err);
                            }
                        }
                    }
                }
            }
            Message::WorkspaceClosePreview(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.browser.preview = None;
                }
            }
            Message::WorkspaceSearchPrompt(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.bar = BottomBar::WorkspaceSearch {
                        query: ui.search.query.clone(),
                    };
                }
            }
            Message::WorkspaceSearchToggleCase(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.search.case_sensitive = !ui.search.case_sensitive;
                }
                if self
                    .windows_ui
                    .get(&win)
                    .is_some_and(|u| !u.search.query.is_empty())
                {
                    return self.start_workspace_search(win);
                }
            }
            Message::WorkspaceSearchToggleWord(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.search.whole_word = !ui.search.whole_word;
                }
                if self
                    .windows_ui
                    .get(&win)
                    .is_some_and(|u| !u.search.query.is_empty())
                {
                    return self.start_workspace_search(win);
                }
            }
            Message::WorkspaceSearchToggleRegex(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.search.is_regex = !ui.search.is_regex;
                }
                if self
                    .windows_ui
                    .get(&win)
                    .is_some_and(|u| !u.search.query.is_empty())
                {
                    return self.start_workspace_search(win);
                }
            }
            Message::WorkspaceSearchCancel(win) => {
                self.cancel_workspace_search(win);
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.search.outcome = Some(SearchOutcome::Cancelled);
                }
            }
            Message::WorkspaceSearchClear(win) => {
                self.cancel_workspace_search(win);
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.search.query.clear();
                    ui.search.outcome = None;
                }
            }
            Message::WorkspaceSearchFinished {
                window: win,
                seq,
                outcome,
            } => {
                if let Some(ui) = self.windows_ui.get_mut(&win)
                    && ui.search.seq == seq
                {
                    ui.search.searching = false;
                    ui.search_cancel = None;
                    ui.search.outcome = Some(outcome);
                }
            }
            Message::OpenSearchMatch {
                window: win,
                path,
                line,
                col,
            } => {
                return self.open_file_at_line_col(win, &path, line, col);
            }
            Message::OpenWorkspaceFile(win, rel) => match self.open_file_in_window(win, &rel) {
                Ok((_, task)) => {
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.git.diff = None;
                    }
                    return task;
                }
                Err(err) => {
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.notice = Some(format!("Open failed · {err}"));
                    }
                }
            },
            Message::ShowHelpOverlay(win, kind) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.help_overlay = Some(kind);
                    ui.settings_open = false;
                    ui.palette = None;
                }
            }
            Message::CloseHelpOverlay(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.help_overlay = None;
                }
            }
            Message::SaveSessionNow(win) => {
                let snap = self.snapshot_window(win);
                match self.session_store.save_now(&snap) {
                    Ok(()) => {
                        self.pending_recovery = None;
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some("Session snapshot saved".to_owned());
                        }
                    }
                    Err(err) => {
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some(format!("Session save failed · {err}"));
                        }
                    }
                }
            }
            Message::SaveNamedWorkspacePrompt(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.bar = BottomBar::SaveWorkspace {
                        input: String::new(),
                        error: None,
                    };
                }
            }
            Message::RestoreNamedWorkspace(win, name) => {
                if self.window_has_dirty_docs(win) {
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.notice =
                            Some("Save dirty documents before switching workspace".to_owned());
                    }
                    return Task::none();
                }
                let Some(snap) = self.session_store.named_workspaces().get(&name).cloned() else {
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.notice = Some(format!("Workspace '{name}' not found"));
                    }
                    return Task::none();
                };
                match self.restore_snapshot_staged(win, &snap, false) {
                    Ok(task) => {
                        self.autosave_window(win);
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some(format!("Restored workspace '{name}'"));
                        }
                        return task;
                    }
                    Err(err) => {
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some(format!("Workspace restore failed · {err}"));
                        }
                    }
                }
            }
            Message::DeleteNamedWorkspace(win, name) => {
                if self.session_store.delete_named_workspace(&name)
                    && let Some(ui) = self.windows_ui.get_mut(&win)
                {
                    ui.notice = Some(format!("Deleted workspace '{name}'"));
                }
            }
            Message::RetryRecovery(win) => {
                let Some(recovery) = self.pending_recovery.clone() else {
                    return Task::none();
                };
                let target = if recovery.from_disk {
                    match self.session_store.load_session() {
                        Ok(Some(fresh)) => Ok(fresh),
                        Ok(None) => recovery
                            .snapshot
                            .clone()
                            .ok_or_else(|| "session.json no longer exists".to_owned()),
                        Err(err) => Err(err),
                    }
                } else {
                    recovery
                        .snapshot
                        .clone()
                        .ok_or_else(|| "no snapshot available to retry".to_owned())
                };
                match target {
                    Ok(snap) => {
                        match self.restore_snapshot_staged(win, &snap, recovery.from_disk) {
                            Ok(task) => {
                                if let Some(ui) = self.windows_ui.get_mut(&win) {
                                    ui.notice = Some("Session recovered".to_owned());
                                }
                                return task;
                            }
                            Err(err) => {
                                if let Some(ui) = self.windows_ui.get_mut(&win) {
                                    ui.notice = Some(format!("Retry failed · {err}"));
                                }
                            }
                        }
                    }
                    Err(err) => {
                        self.pending_recovery = Some(RecoveryState {
                            snapshot: recovery.snapshot,
                            error: err.clone(),
                            from_disk: recovery.from_disk,
                        });
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some(format!("Retry failed · {err}"));
                        }
                    }
                }
            }
            Message::AdoptCurrentLayout(win) => {
                let snap = self.snapshot_window(win);
                match self.session_store.save_now(&snap) {
                    Ok(()) => {
                        self.pending_recovery = None;
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice =
                                Some("Adopted current layout · Autosave resumed".to_owned());
                        }
                    }
                    Err(err) => {
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some(format!("Adopt failed · {err}"));
                        }
                    }
                }
            }
            Message::AddProfilePrompt(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.bar = BottomBar::AddProfile {
                        input: String::new(),
                        error: None,
                    };
                }
            }
            Message::LaunchShellProfile(win, profile_id) => {
                let Some(prof) = self
                    .profile_store
                    .profiles()
                    .iter()
                    .find(|p| p.id == profile_id)
                    .cloned()
                else {
                    return Task::none();
                };
                let mut launch = self.launch.clone();
                launch.program = prof.program.into();
                launch.args = prof.args.into_iter().map(Into::into).collect();
                if let Some(dir) = prof.cwd {
                    launch.cwd = dir;
                }
                for (k, v) in prof.env {
                    launch.env.push((k.into(), v.into()));
                }
                let sid = self.workspace.next_session_id();
                self.terminals.insert(sid, TerminalPane::new(launch));
                if let Ok((tid, _)) = self.workspace.open_tab(win, PaneKind::Terminal(sid)) {
                    self.workspace.rename_tab(win, tid, Some(prof.name.clone()));
                    self.reconcile_hibernation();
                    self.sync_workspace_to_active_terminal(win);
                    self.autosave_window(win);
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.notice = Some(format!("Launched profile '{}'", prof.name));
                    }
                } else {
                    self.terminals.remove(&sid);
                }
            }
            Message::DeleteShellProfile(win, profile_id) => {
                match self.profile_store.delete(&profile_id) {
                    Ok(true) => {
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some("Deleted shell profile".to_owned());
                        }
                    }
                    Ok(false) => {}
                    Err(err) => {
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some(format!("Profile delete failed · {err}"));
                        }
                    }
                }
            }
            Message::AddSnippetPrompt(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.bar = BottomBar::AddSnippet {
                        input: String::new(),
                        error: None,
                    };
                }
            }
            Message::InjectSnippet(win, snippet_id) => {
                let Some(content) = self
                    .snippet_store
                    .snippets()
                    .iter()
                    .find(|s| s.id == snippet_id)
                    .map(|s| s.content.clone())
                else {
                    return Task::none();
                };
                self.insert_text(win, &content, true);
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.notice = Some("Injected snippet".to_owned());
                }
            }
            Message::DeleteSnippet(win, snippet_id) => {
                if let Ok(true) = self.snippet_store.delete(&snippet_id)
                    && let Some(ui) = self.windows_ui.get_mut(&win)
                {
                    ui.notice = Some("Deleted snippet".to_owned());
                }
            }
            Message::PasteClipboardItem(win, entry_id) => {
                if let Some(text) = self
                    .clipboard_store
                    .entries()
                    .iter()
                    .find(|e| e.id == entry_id)
                    .map(|e| e.text.clone())
                {
                    self.insert_text(win, &text, true);
                }
            }
            Message::CopyClipboardItem(win, entry_id) => {
                if let Some(text) = self
                    .clipboard_store
                    .entries()
                    .iter()
                    .find(|e| e.id == entry_id)
                    .map(|e| e.text.clone())
                {
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.notice = Some("Copied to clipboard".to_owned());
                    }
                    return clipboard::write(text);
                }
            }
            Message::DeleteClipboardItem(win, entry_id) => {
                if let Ok(true) = self.clipboard_store.delete(&entry_id)
                    && let Some(ui) = self.windows_ui.get_mut(&win)
                {
                    ui.notice = Some("Removed clipboard item".to_owned());
                }
            }
            Message::ClearClipboard(win) => {
                let _ = self.clipboard_store.clear();
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.notice = Some("Cleared clipboard history".to_owned());
                }
            }
            Message::ToggleHistoryLogging(win) => {
                let next = !self.settings_store.current().history_logging_enabled;
                self.persist_settings_mutation(|s| s.history_logging_enabled = next);
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.notice = Some(if next {
                        "Terminal history logging enabled".to_owned()
                    } else {
                        "Terminal history logging paused".to_owned()
                    });
                }
            }
            Message::SearchHistoryPrompt(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.bar = BottomBar::SearchHistory {
                        query: self.history_query.clone(),
                    };
                }
                self.history_viewer = None;
                self.refresh_history_list();
            }
            Message::ClearHistoryFilter(_win) => {
                self.history_query.clear();
                self.refresh_history_list();
            }
            Message::ViewHistorySession(win, session_id) => {
                self.history_store.flush();
                let title = self
                    .history_sessions
                    .iter()
                    .find(|s| s.id == session_id)
                    .map(|s| s.title.clone())
                    .unwrap_or_else(|| "Session".to_owned());
                match self
                    .history_store
                    .get_scrollback_page(&session_id, i64::MAX, 40)
                {
                    Ok(page) => {
                        let mode = self.settings_store.current().preview_mode;
                        let viewer = HistoryViewerState {
                            session_id,
                            title,
                            page,
                        };
                        if mode == PreviewOpenMode::Inline {
                            self.history_viewer = Some(viewer);
                        } else {
                            return self.open_history_preview(win, viewer, mode);
                        }
                    }
                    Err(err) => {
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some(format!("History read failed · {err}"));
                        }
                    }
                }
            }
            Message::CloseHistoryViewer(_win) => {
                self.history_viewer = None;
            }
            Message::LoadOlderScrollback(win) => {
                if let Some(viewer) = self.history_viewer.as_mut()
                    && viewer.page.has_more
                    && let Some(before_id) = viewer.page.oldest_chunk_id
                {
                    match self
                        .history_store
                        .get_scrollback_page(&viewer.session_id, before_id, 40)
                    {
                        Ok(page) => viewer.prepend(page),
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.notice = Some(format!("Scrollback load failed · {err}"));
                            }
                        }
                    }
                }
            }
            Message::DeleteHistorySession(win, session_id) => {
                if self
                    .history_viewer
                    .as_ref()
                    .is_some_and(|v| v.session_id == session_id)
                {
                    self.history_viewer = None;
                }
                match self.history_store.delete_session(&session_id) {
                    Ok(_) => self.refresh_history_list(),
                    Err(err) => {
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some(format!("History delete failed · {err}"));
                        }
                    }
                }
            }
            Message::ClearHistory(win) => {
                self.history_viewer = None;
                match self.history_store.clear_all() {
                    Ok(()) => {
                        self.history_sessions.clear();
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some("Cleared terminal history".to_owned());
                        }
                    }
                    Err(err) => {
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some(format!("History clear failed · {err}"));
                        }
                    }
                }
            }
            Message::RetryHistoryDb(win) => match self.history_store.retry_open() {
                Ok(()) => {
                    self.refresh_history_list();
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.notice = Some("History database recovered".to_owned());
                    }
                }
                Err(err) => {
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.notice = Some(format!("History DB unavailable · {err}"));
                    }
                }
            },
            Message::GitRefresh(win) => {
                self.refresh_git_panel(win);
            }
            Message::GitSelectTab(win, tab) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.git.tab = tab;
                    ui.git.confirm_discard = None;
                }
                self.refresh_git_panel(win);
            }
            Message::GitStageFile(win, path) => {
                if let Some(root) = self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.git.status.as_ref().map(|s| s.repo_root.clone()))
                {
                    if let Err(err) = git_stage(&root, &[path])
                        && let Some(ui) = self.windows_ui.get_mut(&win)
                    {
                        ui.git.error = Some(err.to_string());
                    } else {
                        self.refresh_git_panel(win);
                    }
                }
            }
            Message::GitUnstageFile(win, path) => {
                if let Some(root) = self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.git.status.as_ref().map(|s| s.repo_root.clone()))
                {
                    if let Err(err) = git_unstage(&root, &[path])
                        && let Some(ui) = self.windows_ui.get_mut(&win)
                    {
                        ui.git.error = Some(err.to_string());
                    } else {
                        self.refresh_git_panel(win);
                    }
                }
            }
            Message::GitStageAll(win) => {
                if let Some(root) = self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.git.status.as_ref().map(|s| s.repo_root.clone()))
                {
                    if let Err(err) = git_stage_all(&root)
                        && let Some(ui) = self.windows_ui.get_mut(&win)
                    {
                        ui.git.error = Some(err.to_string());
                    } else {
                        self.refresh_git_panel(win);
                    }
                }
            }
            Message::GitUnstageAll(win) => {
                if let Some(root) = self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.git.status.as_ref().map(|s| s.repo_root.clone()))
                {
                    if let Err(err) = git_unstage_all(&root)
                        && let Some(ui) = self.windows_ui.get_mut(&win)
                    {
                        ui.git.error = Some(err.to_string());
                    } else {
                        self.refresh_git_panel(win);
                    }
                }
            }
            Message::GitRequestDiscard(win, path) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.git.confirm_discard = Some(path);
                }
            }
            Message::GitConfirmDiscard(win, path) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.git.confirm_discard = None;
                }
                if let Some(root) = self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.git.status.as_ref().map(|s| s.repo_root.clone()))
                {
                    match git_discard_tracked(&root, &path) {
                        Ok(()) => {
                            self.refresh_git_panel(win);
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.notice = Some(format!("Discarded tracked edits in {path}"));
                            }
                        }
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.git.error = Some(err.to_string());
                            }
                        }
                    }
                }
            }
            Message::GitCancelDiscard(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.git.confirm_discard = None;
                }
            }
            Message::GitCommitPrompt(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.bar = BottomBar::GitCommit {
                        message: String::new(),
                        error: None,
                    };
                }
            }
            Message::GitOpenDiff {
                window: win,
                path,
                staged,
                untracked,
            } => {
                if let Some(root) = self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.git.status.as_ref().map(|s| s.repo_root.clone()))
                {
                    match git_diff(&root, &path, staged, untracked) {
                        Ok(diff) => {
                            let mode = self.settings_store.current().preview_mode;
                            match mode {
                                PreviewOpenMode::Inline | PreviewOpenMode::Modal => {
                                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                                        ui.git.diff = Some(diff);
                                        ui.git.error = None;
                                    }
                                }
                                PreviewOpenMode::Split
                                | PreviewOpenMode::Tab
                                | PreviewOpenMode::Window => {
                                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                                        ui.git.error = None;
                                    }
                                    let content = format_git_diff_text(&diff);
                                    return self.open_preview_with_mode(
                                        win,
                                        "Diff",
                                        diff.path,
                                        content,
                                        diff.truncated,
                                        mode,
                                    );
                                }
                            }
                        }
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.git.error = Some(err.to_string());
                            }
                        }
                    }
                }
            }
            Message::GitCloseDiff(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.git.diff = None;
                }
            }
            Message::GitCheckoutBranch(win, branch) => {
                if let Some(root) = self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.git.status.as_ref().map(|s| s.repo_root.clone()))
                {
                    match git_checkout(&root, &branch) {
                        Ok(()) => {
                            self.refresh_git_panel(win);
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.notice = Some(format!("Switched to branch '{branch}'"));
                            }
                        }
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.git.error = Some(err.to_string());
                            }
                        }
                    }
                }
            }
            Message::GitPull(win) => {
                if let Some(root) = self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.git.status.as_ref().map(|s| s.repo_root.clone()))
                {
                    match git_pull(&root) {
                        Ok(msg) => {
                            self.refresh_git_panel(win);
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.notice = Some(format!("Git pull · {msg}"));
                            }
                        }
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.git.error = Some(err.to_string());
                            }
                        }
                    }
                }
            }
            Message::GitPush(win) => {
                if let Some(root) = self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.git.status.as_ref().map(|s| s.repo_root.clone()))
                {
                    match git_push(&root) {
                        Ok(msg) => {
                            self.refresh_git_panel(win);
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.notice = Some(format!("Git push · {msg}"));
                            }
                        }
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.git.error = Some(err.to_string());
                            }
                        }
                    }
                }
            }
            Message::GitCreateBranchPrompt(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.bar = BottomBar::GitCreateBranch {
                        input: String::new(),
                        error: None,
                    };
                }
            }
            Message::GitDeleteBranch(win, branch) => {
                if let Some(root) = self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.git.status.as_ref().map(|s| s.repo_root.clone()))
                {
                    match git_delete_branch(&root, &branch, false) {
                        Ok(()) => {
                            self.refresh_git_panel(win);
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.notice = Some(format!("Deleted branch '{branch}'"));
                            }
                        }
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.git.error = Some(err.to_string());
                            }
                        }
                    }
                }
            }
            Message::GitStashPushPrompt(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.bar = BottomBar::GitStashPush {
                        input: String::new(),
                        error: None,
                    };
                }
            }
            Message::GitStashPushUntracked(win) => {
                if let Some(root) = self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.git.status.as_ref().map(|s| s.repo_root.clone()))
                {
                    match git_stash_push(&root, None, true) {
                        Ok(msg) => {
                            self.refresh_git_panel(win);
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.notice = Some(format!("Git stash · {msg}"));
                            }
                        }
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.git.error = Some(err.to_string());
                            }
                        }
                    }
                }
            }
            Message::GitStashPop(win, idx) => {
                if let Some(root) = self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.git.status.as_ref().map(|s| s.repo_root.clone()))
                {
                    match git_stash_pop(&root, idx) {
                        Ok(msg) => {
                            self.refresh_git_panel(win);
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.notice = Some(msg);
                            }
                        }
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.git.error = Some(err.to_string());
                            }
                        }
                    }
                }
            }
            Message::GitStashApply(win, idx) => {
                if let Some(root) = self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.git.status.as_ref().map(|s| s.repo_root.clone()))
                {
                    match git_stash_apply(&root, idx) {
                        Ok(msg) => {
                            self.refresh_git_panel(win);
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.notice = Some(msg);
                            }
                        }
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.git.error = Some(err.to_string());
                            }
                        }
                    }
                }
            }
            Message::GitStashDrop(win, idx) => {
                if let Some(root) = self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.git.status.as_ref().map(|s| s.repo_root.clone()))
                {
                    match git_stash_drop(&root, idx) {
                        Ok(msg) => {
                            self.refresh_git_panel(win);
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.notice = Some(msg);
                            }
                        }
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.git.error = Some(err.to_string());
                            }
                        }
                    }
                }
            }
            Message::GitStageHunk(win, hunk_idx) => {
                let info = self.windows_ui.get(&win).and_then(|u| {
                    let root = u.git.status.as_ref()?.repo_root.clone();
                    let diff = u.git.diff.as_ref()?;
                    let hunk = diff.hunks.iter().find(|h| h.index == hunk_idx)?;
                    Some((root, diff.path.clone(), diff.staged, hunk.patch.clone()))
                });
                if let Some((root, path, staged, patch)) = info {
                    match git_stage_hunk(&root, &patch) {
                        Ok(()) => {
                            self.refresh_git_panel(win);
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.git.diff = git_diff(&root, &path, staged, false).ok();
                                ui.notice = Some("Staged hunk".to_owned());
                            }
                        }
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.git.error = Some(err.to_string());
                            }
                        }
                    }
                }
            }
            Message::GitUnstageHunk(win, hunk_idx) => {
                let info = self.windows_ui.get(&win).and_then(|u| {
                    let root = u.git.status.as_ref()?.repo_root.clone();
                    let diff = u.git.diff.as_ref()?;
                    let hunk = diff.hunks.iter().find(|h| h.index == hunk_idx)?;
                    Some((root, diff.path.clone(), diff.staged, hunk.patch.clone()))
                });
                if let Some((root, path, staged, patch)) = info {
                    match git_unstage_hunk(&root, &patch) {
                        Ok(()) => {
                            self.refresh_git_panel(win);
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.git.diff = git_diff(&root, &path, staged, false).ok();
                                ui.notice = Some("Unstaged hunk".to_owned());
                            }
                        }
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.git.error = Some(err.to_string());
                            }
                        }
                    }
                }
            }
            Message::GitDiscardHunk(win, hunk_idx) => {
                let info = self.windows_ui.get(&win).and_then(|u| {
                    let root = u.git.status.as_ref()?.repo_root.clone();
                    let diff = u.git.diff.as_ref()?;
                    let hunk = diff.hunks.iter().find(|h| h.index == hunk_idx)?;
                    Some((root, diff.path.clone(), diff.staged, hunk.patch.clone()))
                });
                if let Some((root, path, staged, patch)) = info {
                    match git_discard_hunk(&root, &patch) {
                        Ok(()) => {
                            self.refresh_git_panel(win);
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.git.diff = git_diff(&root, &path, staged, false).ok();
                                ui.notice = Some("Discarded hunk".to_owned());
                            }
                        }
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.git.error = Some(err.to_string());
                            }
                        }
                    }
                }
            }
            Message::ScriptsRefresh(win) => {
                self.refresh_scripts_panel(win);
            }
            Message::ScriptsRunTask(win, task_id) => {
                let task = self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.scripts.tasks.iter().find(|t| t.id == task_id).cloned());
                if let Some(t) = task {
                    let mut launch = self.launch.clone();
                    launch.program = t.program.into();
                    launch.args = t.args.into_iter().map(Into::into).collect();
                    launch.cwd = t.cwd;
                    let sid = self.workspace.next_session_id();
                    self.terminals.insert(sid, TerminalPane::new(launch));
                    if let Ok((tid, _)) = self.workspace.open_tab(win, PaneKind::Terminal(sid)) {
                        self.workspace.rename_tab(
                            win,
                            tid,
                            Some(format!("{}: {}", t.source.label(), t.name)),
                        );
                        self.reconcile_hibernation();
                        self.sync_workspace_to_active_terminal(win);
                        self.autosave_window(win);
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some(format!("Running {}", t.display_command));
                        }
                    } else {
                        self.terminals.remove(&sid);
                    }
                }
            }
            Message::ReplacePrompt(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.bar = BottomBar::Replace {
                        input: String::new(),
                        error: None,
                    };
                }
            }
            Message::ConfirmOscEdit(win) => {
                let req = self
                    .windows_ui
                    .get_mut(&win)
                    .and_then(|u| u.pending_osc_edit.take());
                if let Some(r) = req {
                    return self.open_file_at_line_col(
                        win,
                        &r.path,
                        r.line.unwrap_or(1),
                        r.col.unwrap_or(1),
                    );
                }
            }
            Message::DismissOscEdit(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.pending_osc_edit = None;
                }
            }
            Message::ToggleSettings(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.settings_open = !ui.settings_open;
                    if ui.settings_open {
                        ui.bar = BottomBar::None;
                    }
                }
            }
            Message::SettingsSelectTab(win, tab) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.settings_tab = tab;
                }
            }
            Message::SelectTheme(id) => {
                self.persist_settings_mutation(|s| s.theme = id);
            }
            Message::SetFontSize(size) => {
                let clamped = size.clamp(9.0, 32.0);
                self.persist_settings_mutation(|s| s.font_size = clamped);
            }
            Message::SetOpacity(op) => {
                let clamped = (op * 100.0).round().clamp(30.0, 100.0) / 100.0;
                self.persist_settings_mutation(|s| s.opacity = clamped);
            }
            Message::SetCursorStyle(style) => {
                self.persist_settings_mutation(|s| s.cursor_style = style);
            }
            Message::SetMaxActiveTerminals(limit) => {
                let clamped = limit.clamp(1, 32);
                self.max_active_override = None;
                self.persist_settings_mutation(|s| s.max_active_terminals = clamped);
            }
            Message::SetRendererPref(pref) => {
                self.persist_settings_mutation(|s| s.renderer = pref);
            }
            Message::EditCustomTheme(win, name) => {
                if let Some(pal) = self
                    .settings_store
                    .current()
                    .custom_themes
                    .get(&name)
                    .copied()
                    && let Some(ui) = self.windows_ui.get_mut(&win)
                {
                    ui.custom_draft = CustomThemeDraft::from_palette(name, &pal);
                    ui.settings_tab = SettingsTab::CustomTheme;
                }
            }
            Message::DeleteCustomTheme(name) => {
                self.persist_settings_mutation(|s| {
                    s.custom_themes.remove(&name);
                    if s.theme == name {
                        s.theme = vet_core::DEFAULT_THEME_ID.to_owned();
                    }
                });
            }
            Message::CustomThemeNameChanged(win, name) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.custom_draft.name = name;
                    ui.custom_draft.error = None;
                }
            }
            Message::CustomThemeTokenChanged(win, key, val) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.custom_draft.tokens.insert(key, val);
                    ui.custom_draft.error = None;
                }
            }
            Message::CloneActiveToCustomTheme(win) => {
                let pal = self.palette;
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    let name = if ui.custom_draft.name.trim().is_empty() {
                        "custom-1".to_owned()
                    } else {
                        ui.custom_draft.name.clone()
                    };
                    ui.custom_draft = CustomThemeDraft::from_palette(name, &pal);
                }
            }
            Message::SaveCustomTheme(win) => {
                let built = self
                    .windows_ui
                    .get(&win)
                    .map(|u| u.custom_draft.build_palette());
                match built {
                    Some(Ok((name, pal))) => {
                        self.persist_settings_mutation(|s| {
                            s.custom_themes.insert(name.clone(), pal);
                            s.theme = name;
                        });
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.custom_draft.error = None;
                            ui.notice = Some("Custom theme saved and applied".to_owned());
                        }
                    }
                    Some(Err(err)) => {
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.custom_draft.error = Some(err);
                        }
                    }
                    None => {}
                }
            }
            Message::WindowCloseRequested(iced_id) => {
                let Some(&win) = self.iced_to_win.get(&iced_id) else {
                    return window::close(iced_id);
                };
                return self.update(Message::RequestCloseWindow(win));
            }
            Message::WindowClosed(iced_id) => {
                if let Some(&win) = self.iced_to_win.get(&iced_id) {
                    return self.close_window_now(win);
                }
            }
            Message::WindowFocus(win, focused) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.focused_os = focused;
                    if !focused {
                        ui.modifiers = Modifiers::empty();
                        ui.tab_drag = None;
                        ui.sidebar_drag = None;
                    }
                }
                if !focused && let Some(width) = self.sidebar_width_drag.take() {
                    let clamped = (width.round() as u16).clamp(200, 600);
                    if clamped != self.settings_store.current().sidebar_width {
                        self.persist_settings_mutation(|s| s.sidebar_width = clamped);
                    }
                }
                if let Some(state) = self.workspace.window(win)
                    && let Some(tab) = state.active_tab()
                {
                    for pane in tab.panes() {
                        if let PaneKind::Terminal(sid) = pane.kind
                            && let Some(term) = self.terminals.get_mut(&sid)
                        {
                            if !focused {
                                term.mouse = Default::default();
                            }
                            if term.screen.term.mode().contains(TermMode::FOCUS_IN_OUT) {
                                term.send(if focused { b"\x1b[I" } else { b"\x1b[O" }.to_vec());
                            }
                        }
                    }
                }
            }
            Message::FocusPane(win, pane) => {
                self.commit_rename_if_active(win);
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.sidebar_focused = false;
                }
                self.workspace.focus_pane(win, pane);
                if let Some(PaneKind::Terminal(sid)) = self.focused_pane(win).map(|p| p.kind)
                    && let Some(term) = self.terminals.get_mut(&sid)
                {
                    term.unread_alert = None;
                }
                self.reconcile_hibernation();
                self.sync_workspace_to_active_terminal(win);
            }
            Message::NewTab(win) => {
                self.commit_rename_if_active(win);
                let sid = self.workspace.next_session_id();
                self.terminals
                    .insert(sid, TerminalPane::new(self.launch.clone()));
                if self
                    .workspace
                    .open_tab(win, PaneKind::Terminal(sid))
                    .is_err()
                {
                    self.terminals.remove(&sid);
                } else {
                    self.on_tab_switched(win);
                }
            }
            Message::SelectTab(win, tab_id) => {
                if self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.renaming_tab.as_ref())
                    .is_some_and(|r| r.tab_id != tab_id)
                {
                    self.commit_rename_if_active(win);
                }
                if self.workspace.select_tab(win, tab_id) {
                    self.on_tab_switched(win);
                }
            }
            Message::StartRenameTab(win, tab_id) => {
                let initial = self.workspace.window(win).and_then(|state| {
                    state
                        .tabs
                        .iter()
                        .enumerate()
                        .find(|(_, t)| t.id == tab_id)
                        .map(|(idx, tab)| self.tab_base_label(tab, idx))
                });
                if let Some(draft) = initial {
                    if self.workspace.select_tab(win, tab_id) {
                        self.on_tab_switched(win);
                    }
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.tab_drag = None;
                        ui.sidebar_focused = false;
                        ui.renaming_tab = Some(TabRenameState {
                            tab_id,
                            draft,
                            select_all: true,
                        });
                    }
                }
            }
            Message::CommitRenameTab(win) => {
                self.commit_rename_if_active(win);
            }
            Message::CancelRenameTab(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.renaming_tab = None;
                }
            }
            Message::TabDragPress(win, tab_id, pos) => {
                if self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.renaming_tab.as_ref())
                    .is_some_and(|r| r.tab_id != tab_id)
                {
                    self.commit_rename_if_active(win);
                }
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.sidebar_focused = false;
                    ui.tab_drag = Some(TabDragState {
                        tab_id,
                        start_pos: pos,
                        active: false,
                        target_index: None,
                        split_zone: None,
                    });
                }
            }
            Message::TabDragHover(win, idx, _pos) => {
                if let Some(ui) = self.windows_ui.get_mut(&win)
                    && let Some(drag) = &mut ui.tab_drag
                {
                    drag.active = true;
                    drag.target_index = Some(idx);
                    drag.split_zone = None;
                }
            }
            Message::TabDragSplitZone(win, zone) => {
                if let Some(ui) = self.windows_ui.get_mut(&win)
                    && let Some(drag) = &mut ui.tab_drag
                {
                    drag.active = true;
                    drag.target_index = None;
                    drag.split_zone = zone;
                }
            }
            Message::TabDragEnd(win) => {
                if let Some(drag) = self
                    .windows_ui
                    .get_mut(&win)
                    .and_then(|ui| ui.tab_drag.take())
                {
                    if !drag.active {
                        if self.workspace.select_tab(win, drag.tab_id) {
                            self.on_tab_switched(win);
                        }
                    } else if let Some(zone) = drag.split_zone {
                        if let Some(target_tab) =
                            self.workspace.window(win).and_then(|w| w.active_tab)
                        {
                            let (direction, insert_before) = match zone {
                                SplitDropZone::Left => (SplitDirection::Horizontal, true),
                                SplitDropZone::Right => (SplitDirection::Horizontal, false),
                                SplitDropZone::Bottom => (SplitDirection::Vertical, false),
                            };
                            if self.workspace.merge_tab_as_split(
                                win,
                                drag.tab_id,
                                target_tab,
                                direction,
                                insert_before,
                            ) {
                                self.on_tab_switched(win);
                            }
                        }
                    } else if let Some(target_idx) = drag.target_index {
                        let from_idx = self
                            .workspace
                            .window(win)
                            .and_then(|w| w.tabs.iter().position(|t| t.id == drag.tab_id));
                        if from_idx == Some(target_idx) {
                            if self.workspace.select_tab(win, drag.tab_id) {
                                self.on_tab_switched(win);
                            }
                        } else if self.workspace.reorder_tab(win, drag.tab_id, target_idx) {
                            self.autosave_window(win);
                        }
                    }
                }
            }
            Message::MoveTab(win, tab_id, delta) => {
                if let Some(state) = self.workspace.window(win)
                    && let Some(idx) = state.tabs.iter().position(|t| t.id == tab_id)
                {
                    let len = state.tabs.len();
                    if len > 1 {
                        let target = (idx as isize + delta).clamp(0, len as isize - 1) as usize;
                        self.workspace.reorder_tab(win, tab_id, target);
                        self.autosave_window(win);
                    }
                }
            }
            Message::CloseTab(win, tab_id) => {
                if let Some(tab) = self.workspace.window(win).and_then(|w| w.tab(tab_id))
                    && self.tab_has_dirty_docs(tab)
                {
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.dirty_close = true;
                        ui.notice = Some("Resolve unsaved changes before closing tab".to_owned());
                    }
                    return Task::none();
                }
                if let Some(removed) = self.workspace.close_tab(win, tab_id) {
                    self.cleanup_panes(removed);
                    self.reconcile_hibernation();
                }
                if self
                    .workspace
                    .window(win)
                    .is_some_and(|w| w.tabs.is_empty())
                {
                    return self.close_window_now(win);
                }
                self.sync_workspace_to_active_terminal(win);
                self.autosave_window(win);
            }
            Message::SplitPane {
                window: win,
                target,
                direction,
            } => {
                let sid = self.workspace.next_session_id();
                self.terminals
                    .insert(sid, TerminalPane::new(self.launch.clone()));
                if self
                    .workspace
                    .split_pane(win, target, direction, PaneKind::Terminal(sid))
                    .is_err()
                {
                    self.terminals.remove(&sid);
                } else {
                    self.reconcile_hibernation();
                    self.sync_workspace_to_active_terminal(win);
                    self.autosave_window(win);
                }
            }
            Message::ResizeDivider {
                window: win,
                tab,
                path,
                divider_index,
                delta_fraction,
            } => {
                if self
                    .workspace
                    .resize_divider(win, tab, &path, divider_index, delta_fraction)
                {
                    self.autosave_window(win);
                }
            }
            Message::ResetDivider {
                window: win,
                tab,
                path,
            } => {
                if self.workspace.reset_divider(win, tab, &path) {
                    self.autosave_window(win);
                }
            }
            Message::ExtractPane(win, pane_id) => {
                match self.workspace.extract_pane_to_tab(win, pane_id) {
                    Ok(_) => {
                        self.reconcile_hibernation();
                        self.sync_workspace_to_active_terminal(win);
                        self.autosave_window(win);
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some("Extracted pane to new tab".to_owned());
                        }
                    }
                    Err(e) => {
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some(format!("Extract skipped · {e}"));
                        }
                    }
                }
            }
            Message::UnsplitTab(win, tab_id, keep_pane) => {
                let sibling_dirty = self
                    .workspace
                    .window(win)
                    .and_then(|w| w.tab(tab_id))
                    .is_some_and(|tab| {
                        tab.panes().into_iter().any(|p| {
                            p.id != keep_pane
                                && matches!(p.kind, PaneKind::Editor(did) if self.editors.get(&did).is_some_and(|e| e.doc.is_dirty()))
                        })
                    });
                if sibling_dirty {
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.notice = Some(
                            "Save or close dirty sibling editor before unsplitting".to_owned(),
                        );
                    }
                    return Task::none();
                }
                if let Some(removed) = self.workspace.unsplit_tab(win, tab_id, keep_pane) {
                    self.cleanup_panes(removed);
                    self.reconcile_hibernation();
                    self.sync_workspace_to_active_terminal(win);
                    self.autosave_window(win);
                }
            }
            Message::FlushSync(sid) => {
                if let Some(term) = self.terminals.get_mut(&sid)
                    && term
                        .screen
                        .sync_deadline()
                        .is_some_and(|t| t <= std::time::Instant::now())
                {
                    let reply = term.screen.flush_sync();
                    if !reply.is_empty() {
                        term.send(reply);
                    }
                }
            }
            Message::Resize {
                window: win,
                session: sid,
                size,
            } => {
                if !self.workspace.is_session_owner(win, sid) {
                    return Task::none();
                }
                let osc52_copy = self.settings_store.current().osc52_copy;
                let Some(term) = self.terminals.get_mut(&sid) else {
                    return Task::none();
                };
                if !term.started {
                    term.screen.set_osc52_copy(osc52_copy);
                    let task = term.start(sid, size);
                    self.begin_terminal_history(sid);
                    return task;
                }
                if term.screen.size != size {
                    term.screen.resize(size);
                    if let Some(session) = &term.session
                        && let Err(e) = session.resize(size)
                    {
                        term.notice = Some(e.to_string());
                    }
                }
            }
            Message::RestartTerminal(win, sid) => {
                if !self.workspace.is_session_owner(win, sid) {
                    return Task::none();
                }
                let osc52_copy = self.settings_store.current().osc52_copy;
                if let Some(term) = self.terminals.get_mut(&sid)
                    && term.session.is_none()
                {
                    let size = term.screen.size;
                    term.history_id = None;
                    term.screen.set_osc52_copy(osc52_copy);
                    let task = term.start(sid, size);
                    self.begin_terminal_history(sid);
                    return task;
                }
            }
            Message::Received(sid, batch) => {
                let owner = self.workspace.owner_of_session(sid);
                let Some(term) = self.terminals.get_mut(&sid) else {
                    return Task::none();
                };
                let Some(session) = term.session.as_mut() else {
                    return Task::none();
                };
                let mut should_exit = false;
                let mut logged_chunks: Vec<String> = Vec::new();
                let mut osc_edits: Vec<OscEditRequest> = Vec::new();
                let mut osc52_clips: Vec<String> = Vec::new();
                let mut bell_rang = false;
                let mut term_notes = Vec::new();
                let mut completed_cmds = Vec::new();
                let mut reported_cwd: Option<PathBuf> = None;
                let mut session_exited = false;
                let prev_cwd = term
                    .last_cwd
                    .clone()
                    .unwrap_or_else(|| term.launch.cwd.clone());
                let log_enabled = self.settings_store.current().history_logging_enabled;
                let notifications_enabled = self.settings_store.current().terminal_notifications;
                let items = session.consume(batch);
                let hibernated = term.activity == ActivityState::Hibernated;
                for item in items {
                    match item {
                        Output::Data(data) => {
                            if log_enabled {
                                logged_chunks.push(String::from_utf8_lossy(&data).into_owned());
                            }
                            if hibernated {
                                term.queue_hibernated(data);
                            } else {
                                let reply = term.screen.feed(&data);
                                if !reply.is_empty() {
                                    term.send(reply);
                                }
                                osc_edits.extend(term.screen.take_edit_requests());
                                osc52_clips.extend(term.screen.take_clipboard_writes());
                                if term.screen.take_bell() {
                                    bell_rang = true;
                                }
                                term_notes.extend(term.screen.take_notifications());
                                completed_cmds.extend(term.screen.take_completed_commands());
                                if let Some(cwd) = term.screen.take_reported_cwd() {
                                    reported_cwd = Some(cwd);
                                }
                                if owner
                                    .and_then(|w| self.windows_ui.get(&w))
                                    .is_some_and(|u| matches!(u.bar, BottomBar::Find { .. }))
                                {
                                    term.screen.found = None;
                                }
                            }
                        }
                        Output::Error(error) => term.notice = Some(error),
                        Output::Exited(code) => {
                            term.flush_hibernated();
                            term.screen.flush_sync();
                            term.notice = Some(format!("Process exited · {code}"));
                            term.session = None;
                            session_exited = true;
                            if self.close_on_exit {
                                should_exit = true;
                            }
                        }
                    }
                }
                // Cache the shell directory on output so tab rendering doesn't poll every PID.
                let next_cwd = term
                    .process_cwd()
                    .filter(|path| path.is_dir())
                    .or_else(|| reported_cwd.filter(|path| path.is_dir()));
                let mut cwd_changed: Option<PathBuf> = None;
                if let Some(cwd) = next_cwd {
                    let prev_canon = fs::canonicalize(&prev_cwd).unwrap_or(prev_cwd);
                    let next_canon = fs::canonicalize(&cwd).unwrap_or_else(|_| cwd.clone());
                    if next_canon != prev_canon {
                        cwd_changed = Some(next_canon);
                    }
                    term.last_cwd = Some(cwd);
                }
                let next_task = term.receive(sid);
                let mut extra_tasks: Vec<Task<Message>> = vec![next_task];
                if let Some(last_clip) = osc52_clips.pop() {
                    let _ = self.clipboard_store.capture(&last_clip);
                    extra_tasks.push(clipboard::write(last_clip));
                }
                if let Some(win) = owner {
                    let is_focused_pane = self.focused_pane(win).map(|p| p.kind)
                        == Some(PaneKind::Terminal(sid))
                        && self.windows_ui.get(&win).is_some_and(|u| u.focused_os);
                    if notifications_enabled {
                        let mut alert_msg: Option<(String, String)> = None;
                        if let Some(note) = term_notes.pop() {
                            let title = note.title.unwrap_or_else(|| "Vet Terminal".to_owned());
                            alert_msg = Some((title, note.body));
                        } else if let Some(cmd) = completed_cmds
                            .into_iter()
                            .rev()
                            .find(|c| c.duration_ms >= 10_000)
                        {
                            let status = match cmd.exit_code {
                                Some(0) => "succeeded".to_owned(),
                                Some(code) => format!("failed (exit {code})"),
                                None => "finished".to_owned(),
                            };
                            let secs = cmd.duration_ms / 1000;
                            alert_msg = Some((
                                "Command finished".to_owned(),
                                format!("Background command {status} in {secs}s"),
                            ));
                        } else if bell_rang && !is_focused_pane {
                            alert_msg =
                                Some(("Terminal bell".to_owned(), "Bell triggered".to_owned()));
                        }
                        if let Some((title, body)) = alert_msg {
                            if !is_focused_pane {
                                if let Some(term) = self.terminals.get_mut(&sid) {
                                    term.unread_alert = Some(body.clone());
                                }
                                send_os_notification(&title, &body);
                            }
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.notice = Some(format!("{title} · {body}"));
                            }
                        }
                    }
                    if let Some(new_cwd) = cwd_changed
                        && self.active_tab_terminal_id(win) == Some(sid)
                    {
                        self.sync_workspace_to_cwd(win, new_cwd);
                    }
                    for req in osc_edits {
                        self.handle_osc_edit_request(win, sid, req);
                    }
                }
                if log_enabled && !logged_chunks.is_empty() {
                    if self
                        .terminals
                        .get(&sid)
                        .is_some_and(|t| t.history_id.is_none())
                    {
                        self.begin_terminal_history(sid);
                    }
                    if let Some(hid) = self.terminals.get(&sid).and_then(|t| t.history_id.clone()) {
                        let ts = now_epoch_ms();
                        for chunk in logged_chunks {
                            self.history_store.append_chunk(&hid, ts, chunk);
                        }
                    }
                }
                if session_exited {
                    self.close_terminal_history(sid);
                }
                if should_exit && let Some(win) = owner {
                    return self.update(Message::RequestCloseWindow(win));
                }
                return Task::batch(extra_tasks);
            }
            Message::TerminalMouse {
                window: win,
                session: sid,
                event,
                position,
            } => {
                if !self.workspace.is_session_owner(win, sid) {
                    return Task::none();
                }
                let modifiers = self
                    .windows_ui
                    .get(&win)
                    .map(|u| u.modifiers)
                    .unwrap_or(Modifiers::empty());
                if let Some(term) = self.terminals.get_mut(&sid) {
                    let cwd = Self::live_terminal_cwd(term);
                    return input::handle_pointer(term, win, modifiers, &cwd, event, position);
                }
            }
            Message::EditorViewport {
                window: win,
                doc: did,
                visible_lines,
            } => {
                if !self.workspace.is_document_owner(win, did) {
                    return Task::none();
                }
                if let Some(ed) = self.editors.get_mut(&did) {
                    ed.visible_lines = visible_lines;
                }
            }
            Message::EditorClick {
                window: win,
                doc: did,
                pos,
            } => {
                if !self.workspace.is_document_owner(win, did) {
                    return Task::none();
                }
                let shift = self
                    .windows_ui
                    .get(&win)
                    .is_some_and(|u| u.modifiers.shift());
                if let Some(ed) = self.editors.get_mut(&did) {
                    ed.doc.set_cursor(pos, shift);
                    ed.selecting = true;
                }
            }
            Message::EditorDrag {
                window: win,
                doc: did,
                pos,
            } => {
                if !self.workspace.is_document_owner(win, did) {
                    return Task::none();
                }
                if let Some(ed) = self.editors.get_mut(&did)
                    && ed.selecting
                {
                    ed.doc.set_cursor(pos, true);
                }
            }
            Message::EditorMouseUp {
                window: win,
                doc: did,
            } => {
                if !self.workspace.is_document_owner(win, did) {
                    return Task::none();
                }
                if let Some(ed) = self.editors.get_mut(&did) {
                    ed.selecting = false;
                }
            }
            Message::EditorScroll {
                window: win,
                doc: did,
                delta,
            } => {
                if !self.workspace.is_document_owner(win, did) {
                    return Task::none();
                }
                if let Some(ed) = self.editors.get_mut(&did) {
                    let max_scroll = ed.doc.line_count().saturating_sub(1);
                    ed.doc.scroll_line = ed
                        .doc
                        .scroll_line
                        .saturating_add_signed(delta)
                        .min(max_scroll);
                }
            }
            Message::Find(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win)
                    && !matches!(ui.bar, BottomBar::Find { .. })
                {
                    ui.bar = BottomBar::Find {
                        query: String::new(),
                        error: None,
                    };
                }
                self.run_find(win, false, true);
            }
            Message::OpenFilePrompt(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.bar = BottomBar::OpenFile {
                        input: String::new(),
                        error: None,
                    };
                }
            }
            Message::CloseBar(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.bar = BottomBar::None;
                }
                if let Some(PaneKind::Terminal(sid)) = self.focused_pane(win).map(|p| p.kind)
                    && let Some(term) = self.terminals.get_mut(&sid)
                {
                    term.screen.found = None;
                }
            }
            Message::NextMatch(win, back) => self.run_find(win, back, false),
            Message::SaveDocument(win, did) => {
                let owns = self.workspace.is_document_owner(win, did)
                    || self
                        .windows_ui
                        .get(&win)
                        .is_some_and(|u| u.modal_editor == Some(did));
                if !owns {
                    return Task::none();
                }
                return self.save_document(did);
            }
            Message::DocumentSaved { doc: did, result } => {
                let owner = self.workspace.owner_of_document(did);
                if let Some(ed) = self.editors.get_mut(&did) {
                    match result {
                        Ok((rev, order)) => {
                            ed.doc.complete_save(rev, order);
                            ed.notice = if ed.doc.is_dirty() {
                                Some("Saved older revision (newer edits pending)".to_owned())
                            } else {
                                Some("Saved".to_owned())
                            };
                        }
                        Err(err) => {
                            ed.notice = Some(format!("Save failed · {err}"));
                            if let Some(win) = owner
                                && let Some(ui) = self.windows_ui.get_mut(&win)
                            {
                                ui.close_after_save = false;
                                ui.notice = Some(format!("Save failed · {err}"));
                            }
                            return Task::none();
                        }
                    }
                }
                if let Some(win) = owner
                    && self
                        .windows_ui
                        .get(&win)
                        .is_some_and(|u| u.close_after_save)
                    && !self.window_has_dirty_docs(win)
                {
                    return self.close_window_now(win);
                }
            }
            Message::ClosePane(win, pane_id) => {
                let Some(pane) = self.workspace.window(win).and_then(|w| w.pane(pane_id)) else {
                    return Task::none();
                };
                if let PaneKind::Editor(did) = pane.kind
                    && self.editors.get(&did).is_some_and(|e| e.doc.is_dirty())
                {
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.dirty_close = true;
                        ui.notice = Some("Resolve unsaved changes before closing".to_owned());
                    }
                    return Task::none();
                }
                if let Some(removed) = self.workspace.remove_pane(win, pane_id) {
                    self.cleanup_panes(vec![removed]);
                    self.reconcile_hibernation();
                }
                if self
                    .workspace
                    .window(win)
                    .is_some_and(|w| w.tabs.is_empty())
                {
                    return self.close_window_now(win);
                }
                self.sync_workspace_to_active_terminal(win);
                self.autosave_window(win);
            }
            Message::Detach {
                window: src_win,
                scope,
                staged,
            } => {
                if let Some(state) = self.workspace.window(src_win) {
                    match scope {
                        TransferScope::Tab(_) if state.tabs.len() <= 1 => {
                            let has_reattach = self.reattach_target_window(src_win).is_some();
                            if let Some(ui) = self.windows_ui.get_mut(&src_win) {
                                ui.notice = Some(if has_reattach {
                                    "Already in its own window — click reattach to return"
                                        .to_owned()
                                } else {
                                    "Cannot detach the only tab in this window".to_owned()
                                });
                            }
                            return Task::none();
                        }
                        TransferScope::Pane(_) if state.all_panes().len() <= 1 => {
                            if let Some(ui) = self.windows_ui.get_mut(&src_win) {
                                ui.notice =
                                    Some("Cannot detach the only pane in this window".to_owned());
                            }
                            return Task::none();
                        }
                        _ => {}
                    }
                }
                match self.workspace.reserve_transfer(src_win, scope) {
                    Ok(xfer_id) => {
                        let dst_win = self.workspace.open_window();
                        if let Err(e) = self.workspace.bind_transfer_destination(xfer_id, dst_win) {
                            let _ = self.workspace.cancel_transfer(xfer_id);
                            let _ = self.workspace.close_window(dst_win);
                            if let Some(ui) = self.windows_ui.get_mut(&src_win) {
                                ui.notice = Some(format!("Transfer failed · {e}"));
                            }
                            return Task::none();
                        }
                        self.transfer_staged.insert(xfer_id, staged);
                        let mut dst_ui =
                            WindowUi::new(&self.palette, self.active_window_cwd(src_win));
                        dst_ui.staged_transfer = staged.then_some(xfer_id);
                        dst_ui.detached_from = Some(src_win);
                        self.windows_ui.insert(dst_win, dst_ui);
                        if let Some(ui) = self.windows_ui.get_mut(&src_win) {
                            ui.notice = Some(if staged {
                                "Transfer staged — confirm or cancel in new window".to_owned()
                            } else {
                                "Opening destination window…".to_owned()
                            });
                        }
                        let (iced_id, open_task) = window::open(window_settings());
                        self.iced_to_win.insert(iced_id, dst_win);
                        self.win_to_iced.insert(dst_win, iced_id);
                        return open_task.map(move |id| Message::TransferWindowOpened(xfer_id, id));
                    }
                    Err(e) => {
                        if let Some(ui) = self.windows_ui.get_mut(&src_win) {
                            ui.notice = Some(format!("Transfer rejected · {e}"));
                        }
                    }
                }
            }
            Message::ReattachTab(src_win) => {
                self.commit_rename_if_active(src_win);
                let Some(dst_win) = self.reattach_target_window(src_win) else {
                    if let Some(ui) = self.windows_ui.get_mut(&src_win) {
                        ui.notice = Some("No other window to reattach to".to_owned());
                    }
                    return Task::none();
                };
                let Some(tab_id) = self.workspace.window(src_win).and_then(|w| w.active_tab) else {
                    return Task::none();
                };
                match self
                    .workspace
                    .reserve_transfer(src_win, TransferScope::Tab(tab_id))
                {
                    Ok(xfer_id) => {
                        if let Err(e) = self.workspace.bind_transfer_destination(xfer_id, dst_win) {
                            let _ = self.workspace.cancel_transfer(xfer_id);
                            if let Some(ui) = self.windows_ui.get_mut(&src_win) {
                                ui.notice = Some(format!("Reattach failed · {e}"));
                            }
                            return Task::none();
                        }
                        match self.workspace.commit_transfer(xfer_id) {
                            Ok(committed) => {
                                self.on_tab_switched(dst_win);
                                if let Some(ui) = self.windows_ui.get_mut(&dst_win) {
                                    ui.notice = Some("Reattached tab".to_owned());
                                }
                                let mut tasks = Vec::new();
                                if let Some(&dst_iced) = self.win_to_iced.get(&dst_win) {
                                    tasks.push(window::gain_focus(dst_iced));
                                }
                                if committed.source_empty {
                                    tasks.push(self.close_window_now(src_win));
                                } else {
                                    self.autosave_window(src_win);
                                }
                                return Task::batch(tasks);
                            }
                            Err(e) => {
                                let _ = self.workspace.cancel_transfer(xfer_id);
                                if let Some(ui) = self.windows_ui.get_mut(&src_win) {
                                    ui.notice = Some(format!("Reattach failed · {e}"));
                                }
                            }
                        }
                    }
                    Err(e) => {
                        if let Some(ui) = self.windows_ui.get_mut(&src_win) {
                            ui.notice = Some(format!("Reattach rejected · {e}"));
                        }
                    }
                }
            }
            Message::TransferWindowOpened(xfer_id, iced_id) => {
                let staged = self.transfer_staged.get(&xfer_id).copied().unwrap_or(false);
                if self.workspace.pending_transfer(xfer_id).is_none() {
                    return window::close(iced_id);
                }
                if staged {
                    return window::gain_focus(iced_id);
                }
                return self.update(Message::CommitTransfer(xfer_id));
            }
            Message::CommitTransfer(xfer_id) => {
                self.transfer_staged.remove(&xfer_id);
                match self.workspace.commit_transfer(xfer_id) {
                    Ok(committed) => {
                        self.reconcile_hibernation();
                        self.sync_workspace_to_active_terminal(committed.destination);
                        if !committed.source_empty {
                            self.sync_workspace_to_active_terminal(committed.source);
                        }
                        if let Some(ui) = self.windows_ui.get_mut(&committed.destination) {
                            ui.staged_transfer = None;
                            ui.notice = Some("Transferred cleanly".to_owned());
                        }
                        if let Some(ui) = self.windows_ui.get_mut(&committed.source) {
                            ui.notice = None;
                        }
                        let mut tasks = Vec::new();
                        if let Some(&dst_iced) = self.win_to_iced.get(&committed.destination) {
                            tasks.push(window::gain_focus(dst_iced));
                        }
                        if committed.source_empty {
                            tasks.push(self.close_window_now(committed.source));
                        }
                        return Task::batch(tasks);
                    }
                    Err(e) => {
                        if let Some(pending) = self.workspace.pending_transfer(xfer_id).cloned()
                            && let Some(ui) = self.windows_ui.get_mut(&pending.source)
                        {
                            ui.notice = Some(format!("Commit failed · {e}"));
                        }
                    }
                }
            }
            Message::CancelTransfer(xfer_id) => {
                self.transfer_staged.remove(&xfer_id);
                if let Ok(cancelled) = self.workspace.cancel_transfer(xfer_id) {
                    self.reconcile_hibernation();
                    if let Some(src_ui) = self.windows_ui.get_mut(&cancelled.source) {
                        src_ui.notice = Some("Transfer cancelled — source intact".to_owned());
                    }
                    let mut tasks = Vec::new();
                    if let Some(dst_win) = cancelled.destination {
                        tasks.push(self.close_window_now(dst_win));
                    }
                    if let Some(&src_iced) = self.win_to_iced.get(&cancelled.source) {
                        tasks.push(window::gain_focus(src_iced));
                    }
                    return Task::batch(tasks);
                }
            }
            Message::RequestCloseWindow(win) => {
                if let Some(xfer_id) = self.windows_ui.get(&win).and_then(|u| u.staged_transfer) {
                    return self.update(Message::CancelTransfer(xfer_id));
                }
                if self.window_has_dirty_docs(win) {
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.dirty_close = true;
                        ui.settings_open = false;
                        ui.bar = BottomBar::None;
                    }
                    return Task::none();
                }
                return self.close_window_now(win);
            }
            Message::ConfirmSaveAndClose(win) => {
                let dirty_docs: Vec<DocumentId> = self
                    .workspace
                    .window(win)
                    .map(|w| {
                        w.all_panes()
                            .into_iter()
                            .filter_map(|p| match p.kind {
                                PaneKind::Editor(did)
                                    if self.editors.get(&did).is_some_and(|e| e.doc.is_dirty()) =>
                                {
                                    Some(did)
                                }
                                _ => None,
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if dirty_docs.is_empty() {
                    return self.close_window_now(win);
                }
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.dirty_close = false;
                    ui.close_after_save = true;
                }
                let tasks: Vec<Task<Message>> = dirty_docs
                    .into_iter()
                    .map(|did| self.save_document(did))
                    .collect();
                return Task::batch(tasks);
            }
            Message::ConfirmDiscardClose(win) => {
                return self.close_window_now(win);
            }
            Message::CancelDirtyClose(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.dirty_close = false;
                    ui.close_after_save = false;
                    ui.notice = Some("Close cancelled".to_owned());
                }
            }
            Message::Ime(win, event) => match event {
                input_method::Event::Preedit(content, selection) => {
                    let preedit = input_method::Preedit {
                        content,
                        selection,
                        text_size: Some(self.font_size.into()),
                    };
                    if let Some(pane) = self.focused_pane(win) {
                        match pane.kind {
                            PaneKind::Terminal(sid) => {
                                if let Some(t) = self.terminals.get_mut(&sid) {
                                    t.preedit = Some(preedit);
                                }
                            }
                            PaneKind::Editor(did) => {
                                if let Some(e) = self.editors.get_mut(&did) {
                                    e.preedit = Some(preedit);
                                }
                            }
                        }
                    }
                }
                input_method::Event::Commit(data) => {
                    if let Some(pane) = self.focused_pane(win) {
                        match pane.kind {
                            PaneKind::Terminal(sid) => {
                                if let Some(t) = self.terminals.get_mut(&sid) {
                                    t.preedit = None;
                                }
                            }
                            PaneKind::Editor(did) => {
                                if let Some(e) = self.editors.get_mut(&did) {
                                    e.preedit = None;
                                }
                            }
                        }
                    }
                    self.insert_text(win, &data, false);
                }
                _ => {
                    if let Some(pane) = self.focused_pane(win) {
                        match pane.kind {
                            PaneKind::Terminal(sid) => {
                                if let Some(t) = self.terminals.get_mut(&sid) {
                                    t.preedit = None;
                                }
                            }
                            PaneKind::Editor(did) => {
                                if let Some(e) = self.editors.get_mut(&did) {
                                    e.preedit = None;
                                }
                            }
                        }
                    }
                }
            },
            Message::Paste(win, Some(s)) => {
                let _ = self.clipboard_store.capture(&s);
                self.insert_text(win, &s, true);
            }
            Message::Paste(_, None) => {}
            Message::Key(win, event) => return self.handle_key(win, event),
            Message::RemoteSelectTab(win, tab) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.connections.tab = tab;
                }
            }
            Message::RemoteRefresh(win) => {
                self.refresh_connections_panel(win);
                if let Some(ui) = self.windows_ui.get(&win)
                    && ui.connections.tab == ConnectionsTab::Sftp
                    && !ui.connections.sftp_dir.is_empty()
                {
                    let dir = ui.connections.sftp_dir.clone();
                    return self.start_sftp_list_dir(win, dir);
                }
            }
            Message::RemoteAddHostPrompt(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.bar = BottomBar::AddSshHost {
                        edit_id: None,
                        input: String::new(),
                        error: None,
                    };
                }
            }
            Message::RemoteEditHostPrompt(win, host_id) => {
                if let Some(host) = self.ssh_host_store.get(&host_id).cloned()
                    && let Some(ui) = self.windows_ui.get_mut(&win)
                {
                    ui.bar = BottomBar::AddSshHost {
                        edit_id: Some(host.id.clone()),
                        input: format_ssh_host_prompt(&host),
                        error: None,
                    };
                }
            }
            Message::RemoteDeleteHost(win, host_id) => {
                self.sftp_manager.disconnect(&host_id);
                self.tunnel_manager.stop_host_tunnels(&host_id);
                self.active_tunnels_cache = self.tunnel_manager.active_tunnels();
                self.temp_secrets.clear_host(&host_id);
                let _ = self.keyring.delete(&host_id, SecretKind::Password);
                let _ = self.keyring.delete(&host_id, SecretKind::Passphrase);
                match self.ssh_host_store.delete(&host_id) {
                    Ok(true) => {
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            if ui
                                .connections
                                .active_sftp_host
                                .as_ref()
                                .is_some_and(|h| h.id == host_id)
                            {
                                ui.connections.active_sftp_host = None;
                                ui.connections.active_sftp_connection_id = None;
                                ui.connections.sftp_entries.clear();
                                ui.connections.sftp_dir.clear();
                                ui.connections.sftp_preview = None;
                                ui.connections.tab = ConnectionsTab::Hosts;
                            }
                            ui.connections.notice = Some("Deleted SSH host".to_owned());
                            ui.connections.error = None;
                        }
                    }
                    Ok(false) => {}
                    Err(err) => {
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.connections.error = Some(err);
                        }
                    }
                }
            }
            Message::RemoteAddTunnelPrompt(win, host_id) => {
                if let Some(host) = self.ssh_host_store.get(&host_id).cloned()
                    && let Some(ui) = self.windows_ui.get_mut(&win)
                {
                    ui.bar = BottomBar::AddSshTunnel {
                        host_id: host.id,
                        host_name: host.name,
                        input: String::new(),
                        error: None,
                    };
                }
            }
            Message::RemoteStartTunnel(win, host_id, tunnel_id) => {
                if let Some(host) = self.ssh_host_store.get(&host_id).cloned()
                    && let Some(tunnel) = host.tunnels.iter().find(|t| t.id == tunnel_id).cloned()
                {
                    let home = std::env::home_dir();
                    match self.tunnel_manager.start_tunnel(
                        &host,
                        &tunnel,
                        self.host_key_store.path(),
                        home.as_deref(),
                    ) {
                        Ok(pid) => {
                            self.active_tunnels_cache = self.tunnel_manager.active_tunnels();
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.connections.notice = Some(format!(
                                    "Started tunnel {} (PID {pid})",
                                    tunnel.display_summary()
                                ));
                                ui.connections.error = None;
                            }
                        }
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.connections.error = Some(err);
                            }
                        }
                    }
                }
            }
            Message::RemoteStopTunnel(win, tunnel_id) => {
                if self.tunnel_manager.stop_tunnel(&tunnel_id) {
                    self.active_tunnels_cache = self.tunnel_manager.active_tunnels();
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.connections.notice = Some("Stopped SSH tunnel".to_owned());
                        ui.ports.notice = Some("Stopped SSH tunnel".to_owned());
                    }
                }
            }
            Message::RemoteDeleteTunnel(win, host_id, tunnel_id) => {
                self.tunnel_manager.stop_tunnel(&tunnel_id);
                self.active_tunnels_cache = self.tunnel_manager.active_tunnels();
                if let Some(mut host) = self.ssh_host_store.get(&host_id).cloned() {
                    host.tunnels.retain(|t| t.id != tunnel_id);
                    match self.ssh_host_store.upsert(host) {
                        Ok(_) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.connections.notice = Some("Removed SSH tunnel".to_owned());
                                ui.connections.error = None;
                            }
                        }
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.connections.error = Some(err);
                            }
                        }
                    }
                }
            }
            Message::RemotePromptSecret(win, host_id) => {
                if let Some(host) = self.ssh_host_store.get(&host_id).cloned() {
                    let kind = match host.auth_type {
                        SshAuthType::Password => SecretKind::Password,
                        SshAuthType::Key | SshAuthType::Agent => SecretKind::Passphrase,
                    };
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.bar = BottomBar::SshSecretPrompt {
                            host_id: host.id,
                            host_label: host.name,
                            kind,
                            save_to_keyring: false,
                            input: String::new(),
                            error: None,
                        };
                    }
                }
            }
            Message::RemoteConnectSsh(win, host_id) => {
                if let Some(host) = self.ssh_host_store.get(&host_id).cloned() {
                    return self.begin_remote_connect(
                        win,
                        host,
                        None,
                        PendingConnectAction::InteractiveSsh,
                    );
                }
            }
            Message::RemoteConnectSftp(win, host_id) => {
                if let Some(host) = self.ssh_host_store.get(&host_id).cloned() {
                    if self
                        .windows_ui
                        .get(&win)
                        .and_then(|u| u.connections.active_sftp_host.as_ref())
                        .is_some_and(|h| {
                            h.id == host.id && h.profile_fingerprint() == host.profile_fingerprint()
                        })
                        && self.sftp_manager.active_connection_id(&host.id).is_some()
                    {
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.connections.tab = ConnectionsTab::Sftp;
                        }
                        return Task::none();
                    }
                    return self.begin_remote_connect(
                        win,
                        host,
                        None,
                        PendingConnectAction::SftpConnect,
                    );
                }
            }
            Message::RemoteConnectAliasSsh(win, alias) => {
                if let Some(host) = self.resolve_alias_to_host(win, &alias) {
                    return self.begin_remote_connect(
                        win,
                        host,
                        Some(alias),
                        PendingConnectAction::InteractiveSsh,
                    );
                }
            }
            Message::RemoteConnectAliasSftp(win, alias) => {
                if let Some(host) = self.resolve_alias_to_host(win, &alias) {
                    return self.begin_remote_connect(
                        win,
                        host,
                        Some(alias),
                        PendingConnectAction::SftpConnect,
                    );
                }
            }
            Message::RemoteConnectDetectedSftp(win, det) => {
                let user = det.username.unwrap_or_else(|| {
                    std::env::var("USER")
                        .or_else(|_| std::env::var("LOGNAME"))
                        .unwrap_or_else(|_| "root".to_owned())
                });
                let host = SshHost {
                    id: format!("detected:{}:{}", det.host, det.port),
                    name: det.target.clone(),
                    host: det.host,
                    port: det.port,
                    username: user,
                    auth_type: if det.identity_file.is_some() {
                        SshAuthType::Key
                    } else {
                        SshAuthType::Agent
                    },
                    private_key_path: det.identity_file,
                    has_keyring_secret: false,
                    tunnels: Vec::new(),
                };
                return self.begin_remote_connect(
                    win,
                    host,
                    None,
                    PendingConnectAction::SftpConnect,
                );
            }
            Message::RemoteOpenSftpBrowser(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.sidebar_panel = "connections".to_owned();
                    ui.connections.tab = ConnectionsTab::Sftp;
                }
            }
            Message::RemoteTrustApprove(win) => {
                let pending = self
                    .windows_ui
                    .get_mut(&win)
                    .and_then(|u| u.connections.pending_trust.take());
                if let Some(p) = pending
                    && let TrustDecision::Unknown { presented, .. } = p.decision
                {
                    match self
                        .host_key_store
                        .pin_key(&p.host.host, p.host.port, &presented)
                    {
                        Ok(_) => match p.action {
                            PendingConnectAction::InteractiveSsh => {
                                return self.launch_ssh_terminal_tab(
                                    win,
                                    &p.host,
                                    p.alias.as_deref(),
                                );
                            }
                            PendingConnectAction::SftpConnect => {
                                return self.start_sftp_connect(win, p.host);
                            }
                        },
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.connections.error = Some(err.to_string());
                            }
                        }
                    }
                }
            }
            Message::RemoteTrustReplace(win) => {
                let pending = self
                    .windows_ui
                    .get_mut(&win)
                    .and_then(|u| u.connections.pending_trust.take());
                if let Some(p) = pending
                    && let TrustDecision::Changed { presented, .. } = p.decision
                {
                    match self
                        .host_key_store
                        .replace_key(&p.host.host, p.host.port, &presented)
                    {
                        Ok(_) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.connections.notice =
                                    Some(format!("Replaced pinned host key for {}", p.host.name));
                            }
                        }
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.connections.error = Some(err.to_string());
                            }
                        }
                    }
                }
            }
            Message::RemoteTrustCancel(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.connections.pending_trust = None;
                    ui.connections.notice = Some("Host key verification cancelled".to_owned());
                }
            }
            Message::RemoteDisconnectSftp(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    if let Some(cancel) = ui.sftp_transfer_cancel.take() {
                        cancel.store(true, Ordering::Release);
                    }
                    if let Some(host) = ui.connections.active_sftp_host.take() {
                        self.sftp_manager.disconnect(&host.id);
                    }
                    ui.connections.active_sftp_connection_id = None;
                    ui.connections.sftp_dir.clear();
                    ui.connections.sftp_entries.clear();
                    ui.connections.sftp_preview = None;
                    ui.connections.sftp_loading = false;
                    ui.connections.sftp_transferring = false;
                    ui.connections.sftp_transfer_status = None;
                    ui.connections.tab = ConnectionsTab::Hosts;
                    ui.connections.notice = Some("Disconnected SFTP session".to_owned());
                }
            }
            Message::RemoteSftpGoUp(win) => {
                if let Some(ui) = self.windows_ui.get(&win)
                    && !ui.connections.sftp_dir.is_empty()
                {
                    let parent = parent_remote_path(&ui.connections.sftp_dir);
                    return self.start_sftp_list_dir(win, parent);
                }
            }
            Message::RemoteSftpGoHome(win) => {
                return self.start_sftp_list_dir(win, ".".to_owned());
            }
            Message::RemoteSftpToggleHidden(win) => {
                let dir = if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.connections.sftp_show_hidden = !ui.connections.sftp_show_hidden;
                    ui.connections.sftp_dir.clone()
                } else {
                    String::new()
                };
                if !dir.is_empty() {
                    return self.start_sftp_list_dir(win, dir);
                }
            }
            Message::RemoteSftpEnterDir(win, path) => {
                return self.start_sftp_list_dir(win, path);
            }
            Message::RemoteSftpPreviewFile(win, remote_path) => {
                let (host_id, conn_id, seq) = if let Some(ui) = self.windows_ui.get_mut(&win) {
                    let Some(host) = &ui.connections.active_sftp_host else {
                        return Task::none();
                    };
                    let Some(conn_id) = ui.connections.active_sftp_connection_id else {
                        return Task::none();
                    };
                    ui.connections.seq = ui.connections.seq.wrapping_add(1);
                    (host.id.clone(), conn_id, ui.connections.seq)
                } else {
                    return Task::none();
                };
                let sftp = Arc::clone(&self.sftp_manager);
                return Task::perform(
                    async move {
                        let (tx, rx) = async_channel::bounded(1);
                        std::thread::spawn(move || {
                            let res = sftp
                                .preview_file(&host_id, Some(conn_id), &remote_path)
                                .map_err(|e| e.to_string());
                            let _ = tx.send_blocking(res);
                        });
                        rx.recv()
                            .await
                            .unwrap_or_else(|_| Err("SFTP preview worker aborted".to_owned()))
                    },
                    move |result| Message::RemoteSftpPreviewLoaded { win, seq, result },
                );
            }
            Message::RemoteSftpClosePreview(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.connections.sftp_preview = None;
                }
            }
            Message::RemoteSftpOpenFile(win, remote_path) => {
                let (host_id, host_label, conn_id) = if let Some(ui) = self.windows_ui.get(&win) {
                    let Some(host) = &ui.connections.active_sftp_host else {
                        return Task::none();
                    };
                    let Some(conn_id) = ui.connections.active_sftp_connection_id else {
                        return Task::none();
                    };
                    (host.id.clone(), host.name.clone(), conn_id)
                } else {
                    return Task::none();
                };
                let sftp = Arc::clone(&self.sftp_manager);
                let host_id_bg = host_id.clone();
                return Task::perform(
                    async move {
                        let (tx, rx) = async_channel::bounded(1);
                        std::thread::spawn(move || {
                            let res = sftp
                                .read_file(&host_id_bg, Some(conn_id), &remote_path)
                                .map_err(|e| e.to_string());
                            let _ = tx.send_blocking(res);
                        });
                        rx.recv()
                            .await
                            .unwrap_or_else(|_| Err("SFTP open worker aborted".to_owned()))
                    },
                    move |result| Message::RemoteSftpFileLoaded {
                        win,
                        host_id,
                        host_label,
                        result,
                    },
                );
            }
            Message::RemoteSftpUploadPrompt(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.bar = BottomBar::SftpUpload {
                        input: String::new(),
                        error: None,
                    };
                }
            }
            Message::RemoteSftpDownloadFile(win, remote_path) => {
                let fname = remote_path
                    .rsplit('/')
                    .next()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("download")
                    .to_owned();
                let local_path = self.active_window_cwd(win).join(&fname);
                let (host_id, conn_id, conflict, cancel) =
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        let Some(host) = &ui.connections.active_sftp_host else {
                            return Task::none();
                        };
                        let Some(conn_id) = ui.connections.active_sftp_connection_id else {
                            return Task::none();
                        };
                        let cancel = Arc::new(AtomicBool::new(false));
                        ui.sftp_transfer_cancel = Some(Arc::clone(&cancel));
                        ui.connections.sftp_transferring = true;
                        ui.connections.sftp_transfer_status = Some(format!("Downloading {fname}…"));
                        ui.connections.error = None;
                        (
                            host.id.clone(),
                            conn_id,
                            ui.connections.sftp_conflict_policy,
                            cancel,
                        )
                    } else {
                        return Task::none();
                    };
                let sftp = Arc::clone(&self.sftp_manager);
                let label = format!("Downloaded {fname}");
                return Task::perform(
                    async move {
                        let (tx, rx) = async_channel::bounded(1);
                        std::thread::spawn(move || {
                            let res = sftp
                                .download_file(
                                    &host_id,
                                    conn_id,
                                    &remote_path,
                                    &local_path,
                                    conflict,
                                    &cancel,
                                    |_| {},
                                )
                                .map_err(|e| e.to_string());
                            let _ = tx.send_blocking(res);
                        });
                        rx.recv()
                            .await
                            .unwrap_or_else(|_| Err("SFTP download worker aborted".to_owned()))
                    },
                    move |result| Message::RemoteSftpTransferDone { win, label, result },
                );
            }
            Message::RemoteSftpCycleConflict(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.connections.sftp_conflict_policy = match ui.connections.sftp_conflict_policy
                    {
                        ConflictPolicy::FailIfExists => ConflictPolicy::Overwrite,
                        ConflictPolicy::Overwrite => ConflictPolicy::AutoRename,
                        ConflictPolicy::AutoRename => ConflictPolicy::FailIfExists,
                    };
                }
            }
            Message::RemoteSftpCancelTransfer(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    if let Some(cancel) = ui.sftp_transfer_cancel.take() {
                        cancel.store(true, Ordering::Release);
                    }
                    ui.connections.sftp_transfer_status = Some("Cancelling transfer…".to_owned());
                }
            }
            Message::RemoteSftpDirLoaded {
                win,
                seq,
                host,
                result,
            } => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    if ui.connections.seq != seq {
                        return Task::none();
                    }
                    ui.connections.sftp_loading = false;
                    match result {
                        Ok((conn_id, dir, entries)) => {
                            let first_connect =
                                ui.connections.active_sftp_connection_id != Some(conn_id);
                            if first_connect {
                                ui.notice =
                                    Some(format!("SFTP connected · {} (#{conn_id})", host.name));
                            }
                            ui.connections.active_sftp_host = Some(host);
                            ui.connections.active_sftp_connection_id = Some(conn_id);
                            ui.connections.sftp_dir = dir;
                            ui.connections.sftp_entries = entries;
                            ui.connections.error = None;
                            ui.connections.tab = ConnectionsTab::Sftp;
                        }
                        Err(err) => {
                            ui.connections.error = Some(err.clone());
                            ui.notice = Some(err);
                        }
                    }
                }
            }
            Message::RemoteSftpPreviewLoaded { win, seq, result } => {
                if self
                    .windows_ui
                    .get(&win)
                    .is_some_and(|ui| ui.connections.seq != seq)
                {
                    return Task::none();
                }
                match result {
                    Ok(pre) => {
                        let mode = self.settings_store.current().preview_mode;
                        if mode == PreviewOpenMode::Inline {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.connections.sftp_preview = Some(pre);
                                ui.connections.error = None;
                            }
                        } else {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.connections.error = None;
                            }
                            let title = Path::new(&pre.path)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or(&pre.path)
                                .to_owned();
                            return self.open_preview_with_mode(
                                win,
                                "SFTP",
                                title,
                                pre.text,
                                pre.truncated,
                                mode,
                            );
                        }
                    }
                    Err(err) => {
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.connections.error = Some(err);
                        }
                    }
                }
            }
            Message::RemoteSftpFileLoaded {
                win,
                host_id,
                host_label,
                result,
            } => match result {
                Ok(file) => {
                    let doc =
                        Document::from_text(Some(PathBuf::from(&file.path)), &file.content, true);
                    let doc_id = self.workspace.next_document_id();
                    self.editors.insert(
                        doc_id,
                        EditorPane::new_remote(
                            doc,
                            RemoteDocTarget {
                                host_id,
                                host_label: host_label.clone(),
                                connection_id: file.connection_id,
                                remote_path: file.path.clone(),
                            },
                        ),
                    );
                    let mode = self.settings_store.current().editor_mode;
                    match self.attach_existing_editor_with_mode(win, doc_id, None, mode) {
                        Ok(task) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.notice =
                                    Some(format!("Opened remote [SSH:{host_label}] {}", file.path));
                                ui.connections.error = None;
                            }
                            return task;
                        }
                        Err(err) => {
                            self.editors.remove(&doc_id);
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.connections.error = Some(err.clone());
                                ui.notice = Some(err);
                            }
                        }
                    }
                }
                Err(err) => {
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.connections.error = Some(err.clone());
                        ui.notice = Some(err);
                    }
                }
            },
            Message::RemoteSftpTransferDone { win, label, result } => {
                let mut refresh_dir = None;
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.sftp_transfer_cancel = None;
                    ui.connections.sftp_transferring = false;
                    match result {
                        Ok(receipt) => {
                            let short_sha: String = receipt.sha256_hex.chars().take(12).collect();
                            let msg = format!(
                                "{label} ({} B · SHA-256 verified {short_sha}…)",
                                receipt.bytes
                            );
                            ui.connections.sftp_transfer_status = Some(msg.clone());
                            ui.notice = Some(msg);
                            ui.connections.error = None;
                            if !ui.connections.sftp_dir.is_empty() {
                                refresh_dir = Some(ui.connections.sftp_dir.clone());
                            }
                        }
                        Err(err) => {
                            ui.connections.sftp_transfer_status = None;
                            ui.connections.error = Some(err.clone());
                            ui.notice = Some(err);
                        }
                    }
                }
                if let Some(dir) = refresh_dir {
                    return self.start_sftp_list_dir(win, dir);
                }
            }
            Message::OpenExternalUrl(win, url) => {
                if let Some(safe) = vet_terminal::validate_safe_url(&url) {
                    spawn_external_url(safe.clone());
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.notice = Some(format!("Opened {safe}"));
                    }
                }
            }
            Message::DockerSelectTab(win, tab) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.docker.tab = tab;
                }
            }
            Message::DockerRefresh(win) => {
                return self.refresh_docker_panel(win);
            }
            Message::DockerLoaded {
                win,
                containers,
                images,
            } => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.docker.loading = false;
                    match containers {
                        Ok(list) => {
                            ui.docker.containers = list;
                            ui.docker.unavailable = None;
                            ui.docker.error = None;
                        }
                        Err(DockerError::Unavailable(msg)) => {
                            ui.docker.containers.clear();
                            ui.docker.unavailable = Some(msg);
                        }
                        Err(err) => {
                            ui.docker.error = Some(err.to_string());
                        }
                    }
                    match images {
                        Ok(list) => {
                            ui.docker.images = list;
                        }
                        Err(DockerError::Unavailable(msg)) => {
                            ui.docker.images.clear();
                            if ui.docker.unavailable.is_none() {
                                ui.docker.unavailable = Some(msg);
                            }
                        }
                        Err(_) => {}
                    }
                }
            }
            Message::DockerRunAction(win, target, action) => {
                let client = self.docker_client.clone();
                let label = format!("Docker {} '{target}'", action.subcommand());
                return Task::perform(
                    async move {
                        let (tx, rx) = async_channel::bounded(1);
                        std::thread::spawn(move || {
                            let res = client
                                .container_action(&target, action)
                                .map_err(|e| e.to_string());
                            let _ = tx.send_blocking(res);
                        });
                        rx.recv()
                            .await
                            .unwrap_or_else(|_| Err("docker action worker aborted".to_owned()))
                    },
                    move |result| Message::DockerActionDone {
                        win,
                        action_label: label,
                        result,
                    },
                );
            }
            Message::DockerRequestRemove(win, target) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.docker.confirm_remove = Some(target);
                }
            }
            Message::DockerCancelRemove(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.docker.confirm_remove = None;
                }
            }
            Message::DockerConfirmRemove(win) => {
                let target = self
                    .windows_ui
                    .get_mut(&win)
                    .and_then(|u| u.docker.confirm_remove.take());
                if let Some(t) = target {
                    return self.update(Message::DockerRunAction(win, t, DockerAction::Remove));
                }
            }
            Message::DockerActionDone {
                win,
                action_label,
                result,
            } => match result {
                Ok(()) => {
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.docker.notice = Some(format!("{action_label} succeeded"));
                        ui.docker.error = None;
                        ui.notice = Some(format!("{action_label} succeeded"));
                    }
                    return self.refresh_docker_panel(win);
                }
                Err(err) => {
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.docker.error = Some(err.clone());
                        ui.notice = Some(err);
                    }
                }
            },
            Message::DockerFetchLogs(win, target) => {
                let client = self.docker_client.clone();
                let target_bg = target.clone();
                return Task::perform(
                    async move {
                        let (tx, rx) = async_channel::bounded(1);
                        std::thread::spawn(move || {
                            let res = client
                                .container_logs(&target_bg, 100)
                                .map_err(|e| e.to_string());
                            let _ = tx.send_blocking(res);
                        });
                        rx.recv()
                            .await
                            .unwrap_or_else(|_| Err("docker logs worker aborted".to_owned()))
                    },
                    move |result| Message::DockerLogsLoaded {
                        win,
                        target,
                        result,
                    },
                );
            }
            Message::DockerLogsLoaded {
                win,
                target,
                result,
            } => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    match result {
                        Ok(text) => {
                            ui.docker.logs_target = Some(target);
                            ui.docker.logs_text = Some(text);
                            ui.docker.error = None;
                        }
                        Err(err) => {
                            ui.docker.error = Some(err);
                        }
                    }
                }
            }
            Message::DockerCloseLogs(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.docker.logs_target = None;
                    ui.docker.logs_text = None;
                }
            }
            Message::DockerExecContainer(win, target) => {
                let shell = self.settings_store.current().docker_default_shell.clone();
                match build_docker_exec_args(&target, &shell) {
                    Ok(args) => {
                        let mut launch = self.launch.clone();
                        launch.program = self.docker_client.binary().clone();
                        launch.args = args.into_iter().map(Into::into).collect();
                        let sid = self.workspace.next_session_id();
                        self.terminals.insert(sid, TerminalPane::new(launch));
                        if let Ok((tid, pane)) =
                            self.workspace.open_tab(win, PaneKind::Terminal(sid))
                        {
                            self.workspace
                                .rename_tab(win, tid, Some(format!("Docker: {target}")));
                            self.workspace.focus_pane(win, pane);
                            self.reconcile_hibernation();
                            self.sync_workspace_to_active_terminal(win);
                            self.autosave_window(win);
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.docker.notice = Some(format!("Opened exec shell in '{target}'"));
                                ui.notice = Some(format!("Docker exec · {target}"));
                            }
                        } else {
                            self.terminals.remove(&sid);
                        }
                    }
                    Err(err) => {
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.docker.error = Some(err.to_string());
                        }
                    }
                }
            }
            Message::PortsRefresh(win) => {
                self.refresh_ports_panel(win);
            }
            Message::PortsRequestStop(win, entry) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.ports.confirm_stop = Some(entry);
                    ui.ports.error = None;
                }
            }
            Message::PortsCancelStop(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.ports.confirm_stop = None;
                }
            }
            Message::PortsConfirmStop(win) => {
                let pending = self
                    .windows_ui
                    .get_mut(&win)
                    .and_then(|u| u.ports.confirm_stop.take());
                if let Some(target) = pending {
                    match stop_listening_port(&target) {
                        Ok(()) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.ports.notice = Some(format!(
                                    "Stopped {} (:{} · PID {})",
                                    target.process,
                                    target.port,
                                    target.pid.unwrap_or(0)
                                ));
                                ui.ports.error = None;
                                ui.notice = ui.ports.notice.clone();
                            }
                        }
                        Err(err) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.ports.error = Some(err.to_string());
                                ui.notice = Some(err.to_string());
                            }
                        }
                    }
                    self.refresh_ports_panel(win);
                }
            }
            Message::SystemRefreshNow(_win) => {
                self.system_state.snapshot = Some(self.system_monitor.sample());
            }
            Message::SystemMonitorTick => {
                self.system_poll_scheduled = false;
                if self.system_subscriber_count() == 0 {
                    self.system_state.polling_active = false;
                    return Task::none();
                }
                self.system_state.polling_active = true;
                self.system_state.snapshot = Some(self.system_monitor.sample());
                self.system_poll_scheduled = true;
                return schedule_system_tick();
            }
            Message::CheckForUpdates(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.help_overlay = Some(HelpOverlay::About);
                }
                self.update_ui.error = None;
                self.update_ui.restart_blocked_dirty = false;
                match &self.install_mode {
                    InstallMode::PackageManaged { instruction, .. } => {
                        self.update_ui.status = Some(format!(
                            "Package-managed install — update via `{instruction}`"
                        ));
                    }
                    InstallMode::Standalone { .. } => {
                        self.update_ui.status = Some(format!(
                            "Up to date · Vet {} ({})",
                            env!("CARGO_PKG_VERSION"),
                            vet_platform::UPDATE_CHANNEL
                        ));
                    }
                }
            }
            Message::RequestUpdateRestart(win) => {
                let any_dirty = self
                    .workspace
                    .window_ids()
                    .into_iter()
                    .any(|w| self.window_has_dirty_docs(w));
                match check_controlled_restart(any_dirty) {
                    Ok(()) => {
                        self.update_ui.restart_blocked_dirty = false;
                        self.update_ui.status = Some("Ready for controlled restart".to_owned());
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some("All buffers clean · ready to restart".to_owned());
                        }
                    }
                    Err(err) => {
                        self.update_ui.restart_blocked_dirty = true;
                        self.update_ui.error = Some(err.to_string());
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some(err.to_string());
                        }
                    }
                }
            }
            Message::CancelUpdateRestart(win) => {
                self.update_ui.restart_blocked_dirty = false;
                self.update_ui.error = None;
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.notice = Some("Restart cancelled — unsaved edits preserved".to_owned());
                }
            }
            Message::OpenContextMenu(win, pos, kind) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.context_menu = Some(ContextMenuState { pos, kind });
                }
            }
            Message::OpenContextMenuAtCursor(win, kind) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    let pos = ui.cursor_pos;
                    ui.context_menu = Some(ContextMenuState { pos, kind });
                }
            }
            Message::CloseContextMenu(win) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.context_menu = None;
                }
            }
            Message::ContextMenuAction(win, action) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.context_menu = None;
                }
                return self.update(*action);
            }
            Message::WindowCursorMoved(iced_id, pos) => {
                if let Some(&win) = self.iced_to_win.get(&iced_id)
                    && let Some(ui) = self.windows_ui.get_mut(&win)
                {
                    ui.cursor_pos = pos;
                }
            }
            Message::WindowResized(iced_id, size) => {
                if let Some(&win) = self.iced_to_win.get(&iced_id)
                    && let Some(ui) = self.windows_ui.get_mut(&win)
                {
                    ui.window_size = size;
                }
            }
            Message::DetachTabById(win, tid) => {
                let _ = self.workspace.select_tab(win, tid);
                return self.update(Message::Detach {
                    window: win,
                    scope: TransferScope::Tab(tid),
                    staged: false,
                });
            }
            Message::SetSidebarPlacement(placement) => {
                self.persist_settings_mutation(|s| s.sidebar_placement = placement);
            }
            Message::ContextCopyTerminal(_win, sid) => {
                if let Some(selected) = self
                    .terminals
                    .get(&sid)
                    .and_then(|t| t.screen.term.selection_to_string())
                {
                    let _ = self.clipboard_store.capture(&selected);
                    return clipboard::write(selected);
                }
            }
            Message::ContextCopyEditor(_win, did) => {
                if let Some(selected) = self.editors.get(&did).and_then(|e| e.doc.selected_text()) {
                    let _ = self.clipboard_store.capture(&selected);
                    return clipboard::write(selected);
                }
            }
            Message::ContextPaste(win) => {
                return clipboard::read().map(move |data| Message::Paste(win, data));
            }
            Message::ContextClearTerminal(_win, sid) => {
                if let Some(term) = self.terminals.get_mut(&sid)
                    && let Some(session) = &term.session
                {
                    let _ = session.write(b"\x0c".to_vec());
                }
            }
            Message::WindowDrag(win) => {
                if let Some(&iced_id) = self.win_to_iced.get(&win) {
                    return window::drag(iced_id);
                }
            }
            Message::WindowMinimize(win) => {
                if let Some(&iced_id) = self.win_to_iced.get(&win) {
                    return window::minimize(iced_id, true);
                }
            }
            Message::WindowToggleMaximize(win) => {
                if let Some(&iced_id) = self.win_to_iced.get(&win) {
                    return window::toggle_maximize(iced_id);
                }
            }
            Message::WindowCloseButton(win) => {
                if let Some(&iced_id) = self.win_to_iced.get(&win) {
                    return self.update(Message::WindowCloseRequested(iced_id));
                }
            }
        }
        Task::none()
    }

    fn shell_profile_names(&self) -> Vec<String> {
        self.profile_store
            .profiles()
            .iter()
            .map(|p| p.name.clone())
            .collect()
    }

    fn snippet_names(&self) -> Vec<String> {
        self.snippet_store
            .snippets()
            .iter()
            .map(|s| s.name.clone())
            .collect()
    }

    fn quick_open_start(&self, win: WindowId) -> PathBuf {
        if let Some(PaneKind::Editor(id)) = self.focused_pane(win).map(|pane| pane.kind)
            && let Some(editor) = self.editors.get(&id)
            && editor.remote.is_none()
            && let Some(parent) = editor.doc.path().and_then(Path::parent)
        {
            return parent.to_owned();
        }
        self.active_window_cwd(win)
    }

    fn pane_entries(&self, win: WindowId) -> Vec<PaneEntry> {
        let (Some(state), Some(ui)) = (self.workspace.window(win), self.windows_ui.get(&win))
        else {
            return Vec::new();
        };
        let mut tabs: Vec<_> = state.tabs.iter().enumerate().collect();
        tabs.sort_by_key(|(_, tab)| {
            (
                state.active_tab != Some(tab.id),
                ui.recent_tabs
                    .iter()
                    .position(|id| *id == tab.id)
                    .unwrap_or(usize::MAX),
            )
        });
        let mut entries = Vec::new();
        for (index, tab) in tabs {
            let mut panes: Vec<_> = tab.panes().into_iter().enumerate().collect();
            let split = panes.len() > 1;
            panes.sort_by_key(|(_, pane)| pane.id != tab.focused);
            for (i, pane) in panes {
                let (mut title, path, status) = match pane.kind {
                    PaneKind::Editor(id) => {
                        let Some(editor) = self.editors.get(&id) else {
                            continue;
                        };
                        let path = match &editor.remote {
                            Some(target) => target.remote_path.clone(),
                            None => editor
                                .doc
                                .path()
                                .map(display_home_path)
                                .unwrap_or_else(|| "Untitled".into()),
                        };
                        (
                            editor.display_title(),
                            path,
                            PaneStatus::Editor {
                                dirty: editor.doc.is_dirty(),
                            },
                        )
                    }
                    PaneKind::Terminal(id) => {
                        let Some(term) = self.terminals.get(&id) else {
                            continue;
                        };
                        let cwd = Self::live_terminal_cwd(term);
                        let title = term.navigation_title(&cwd, true);
                        let job = term
                            .session
                            .as_ref()
                            .and_then(Session::pid)
                            .and_then(foreground_job);
                        (
                            title,
                            display_home_path(&cwd),
                            PaneStatus::Terminal {
                                running: term.session.is_some(),
                                job,
                            },
                        )
                    }
                };
                if let Some(label) = &tab.label {
                    title = format!("{label} · {title}");
                }
                entries.push(PaneEntry {
                    id: pane.id,
                    tab: index + 1,
                    split: split.then_some(i + 1),
                    title,
                    path,
                    status,
                    current: state.active_tab == Some(tab.id) && pane.id == tab.focused,
                });
            }
        }
        entries
    }

    fn palette_items_for(&self, win: WindowId) -> Vec<PaletteItem> {
        let Some(pal) = self.windows_ui.get(&win).and_then(|u| u.palette.as_ref()) else {
            return Vec::new();
        };
        let named = self.named_workspace_names();
        let profiles = self.shell_profile_names();
        let snippets = self.snippet_names();
        pal.filtered_items(&PaletteCatalog {
            keymap: &self.keymap,
            custom_themes: &self.settings_store.current().custom_themes,
            named_workspaces: &named,
            shell_profiles: &profiles,
            snippets: &snippets,
            recent_cmds: &self.recent_commands,
            recent_files: &self.recent_files,
        })
    }

    fn open_palette(&mut self, win: WindowId, mode: PaletteMode) -> Task<Message> {
        let already_same = self
            .windows_ui
            .get(&win)
            .and_then(|u| u.palette.as_ref())
            .is_some_and(|p| p.mode == mode);
        if already_same {
            if let Some(ui) = self.windows_ui.get_mut(&win) {
                ui.palette = None;
            }
            return Task::none();
        }
        let mut palette = PaletteState::new(mode);
        if mode == PaletteMode::Tabs {
            palette.panes = self.pane_entries(win);
        }
        let Some(ui) = self.windows_ui.get_mut(&win) else {
            return Task::none();
        };
        ui.palette = Some(palette);
        ui.settings_open = false;
        ui.bar = BottomBar::None;
        if mode == PaletteMode::Files {
            ui.scan_id = ui.scan_id.wrapping_add(1);
            let scan_id = ui.scan_id;
            let start = self.quick_open_start(win);
            let (tx, rx) = async_channel::bounded(1);
            std::thread::spawn(move || {
                let root = project_root(&start);
                let files = scan_workspace_files(&root);
                let _ = tx.send_blocking(Message::PaletteFilesScanned(win, scan_id, root, files));
            });
            return Task::perform(
                async move { rx.recv().await.unwrap_or(Message::Ignore) },
                |msg| msg,
            );
        }
        Task::none()
    }

    fn handle_palette_key(
        &mut self,
        win: WindowId,
        key: Key<&str>,
        modifiers: Modifiers,
        text: Option<&str>,
    ) -> Task<Message> {
        let ctrl = modifiers.control() && !modifiers.alt();
        let shift = modifiers.shift();
        match key {
            Key::Named(Named::Escape) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.palette = None;
                }
                Task::none()
            }
            Key::Character("o" | "O") if ctrl && shift => self.open_palette(win, PaletteMode::Tabs),
            Key::Character("p" | "P") if ctrl && shift => {
                self.open_palette(win, PaletteMode::Commands)
            }
            Key::Character("p" | "P") if ctrl && !shift => {
                self.open_palette(win, PaletteMode::Files)
            }
            Key::Named(Named::ArrowDown) => {
                self.update(Message::PaletteMove(win, PaletteMove::Down))
            }
            Key::Named(Named::ArrowUp) => self.update(Message::PaletteMove(win, PaletteMove::Up)),
            Key::Named(Named::PageDown) => {
                self.update(Message::PaletteMove(win, PaletteMove::PageDown))
            }
            Key::Named(Named::PageUp) => {
                self.update(Message::PaletteMove(win, PaletteMove::PageUp))
            }
            Key::Named(Named::Home) => self.update(Message::PaletteMove(win, PaletteMove::First)),
            Key::Named(Named::End) => self.update(Message::PaletteMove(win, PaletteMove::Last)),
            Key::Character("u" | "U") if ctrl => self.update(Message::PaletteClear(win)),
            Key::Named(Named::ArrowRight | Named::Tab) => {
                let items = self.palette_items_for(win);
                if let Some(pal) = self
                    .windows_ui
                    .get_mut(&win)
                    .and_then(|u| u.palette.as_mut())
                {
                    let selected = pal.selected;
                    if pal.apply_right_arrow_completion(&items)
                        && let Some(PaletteItem::Pane(pane)) = items.get(selected)
                    {
                        // Several terminals can have the same completed title.
                        pal.selected = pal
                            .matching_panes()
                            .iter()
                            .position(|p| p.id == pane.id)
                            .unwrap_or(0);
                    }
                }
                Task::none()
            }
            Key::Named(Named::Enter) => {
                let selected = self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.palette.as_ref())
                    .map(|p| p.selected)
                    .unwrap_or(0);
                self.update(Message::PaletteExecute(win, selected))
            }
            Key::Named(Named::Backspace) => {
                if let Some(pal) = self
                    .windows_ui
                    .get_mut(&win)
                    .and_then(|u| u.palette.as_mut())
                {
                    pal.query.pop();
                    pal.selected = 0;
                }
                Task::none()
            }
            _ if !ctrl && !modifiers.alt() => {
                if let Some(s) = text {
                    let clean: String = s.chars().filter(|c| !c.is_control()).collect();
                    if !clean.is_empty()
                        && let Some(pal) = self
                            .windows_ui
                            .get_mut(&win)
                            .and_then(|u| u.palette.as_mut())
                    {
                        pal.query.push_str(&clean);
                        pal.selected = 0;
                    }
                }
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn execute_command(&mut self, win: WindowId, cmd: Command) -> Task<Message> {
        match cmd {
            Command::TogglePaletteCommands => self.open_palette(win, PaletteMode::Commands),
            Command::TogglePaletteFiles => self.open_palette(win, PaletteMode::Files),
            Command::TogglePaletteTabs => self.open_palette(win, PaletteMode::Tabs),
            Command::ToggleSettings => self.update(Message::ToggleSettings(win)),
            Command::ToggleSidebar => self.update(Message::ToggleSidebar),
            Command::ToggleFullscreen => {
                let next_fs = if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.fullscreen = !ui.fullscreen;
                    ui.fullscreen
                } else {
                    false
                };
                if let Some(&iced_id) = self.win_to_iced.get(&win) {
                    return window::set_mode(
                        iced_id,
                        if next_fs {
                            window::Mode::Fullscreen
                        } else {
                            window::Mode::Windowed
                        },
                    );
                }
                Task::none()
            }
            Command::CycleTabBarPosition => {
                let next = match self.settings_store.current().tab_bar_position {
                    TabBarPosition::Top => TabBarPosition::Left,
                    TabBarPosition::Left => TabBarPosition::Right,
                    TabBarPosition::Right => TabBarPosition::Top,
                };
                self.update(Message::SetTabBarPosition(next))
            }
            Command::ShowWelcome => {
                self.update(Message::ShowHelpOverlay(win, HelpOverlay::Welcome))
            }
            Command::ShowAbout => self.update(Message::ShowHelpOverlay(win, HelpOverlay::About)),
            Command::ReloadConfig => self.update(Message::ReloadConfigNow),
            Command::NewTab => self.update(Message::NewTab(win)),
            Command::NextTab => {
                if self.workspace.next_tab(win).is_some() {
                    self.on_tab_switched(win);
                }
                Task::none()
            }
            Command::PrevTab => {
                if self.workspace.prev_tab(win).is_some() {
                    self.on_tab_switched(win);
                }
                Task::none()
            }
            Command::MoveTabLeft => {
                if let Some(tab_id) = self.workspace.window(win).and_then(|w| w.active_tab) {
                    return self.update(Message::MoveTab(win, tab_id, -1));
                }
                Task::none()
            }
            Command::MoveTabRight => {
                if let Some(tab_id) = self.workspace.window(win).and_then(|w| w.active_tab) {
                    return self.update(Message::MoveTab(win, tab_id, 1));
                }
                Task::none()
            }
            Command::CloseTab => {
                if let Some(tab_id) = self.workspace.window(win).and_then(|w| w.active_tab) {
                    return self.update(Message::CloseTab(win, tab_id));
                }
                Task::none()
            }
            Command::SplitHorizontal => {
                if let Some(pane) = self.focused_pane(win) {
                    return self.update(Message::SplitPane {
                        window: win,
                        target: pane.id,
                        direction: SplitDirection::Horizontal,
                    });
                }
                Task::none()
            }
            Command::SplitVertical => {
                if let Some(pane) = self.focused_pane(win) {
                    return self.update(Message::SplitPane {
                        window: win,
                        target: pane.id,
                        direction: SplitDirection::Vertical,
                    });
                }
                Task::none()
            }
            Command::ExtractPane => {
                if let Some(pane) = self.focused_pane(win) {
                    return self.update(Message::ExtractPane(win, pane.id));
                }
                Task::none()
            }
            Command::UnsplitTab => {
                if let Some(tab_id) = self.workspace.window(win).and_then(|w| w.active_tab)
                    && let Some(pane) = self.focused_pane(win)
                {
                    return self.update(Message::UnsplitTab(win, tab_id, pane.id));
                }
                Task::none()
            }
            Command::ClosePane => {
                if let Some(pane) = self.focused_pane(win) {
                    return self.update(Message::ClosePane(win, pane.id));
                }
                Task::none()
            }
            Command::FocusNextPane | Command::FocusPrevPane => {
                self.workspace.cycle_focus(win);
                self.reconcile_hibernation();
                self.sync_workspace_to_active_terminal(win);
                Task::none()
            }
            Command::DetachPane => {
                if let Some(pane) = self.focused_pane(win) {
                    return self.update(Message::Detach {
                        window: win,
                        scope: TransferScope::Pane(pane.id),
                        staged: false,
                    });
                }
                Task::none()
            }
            Command::DetachTab => {
                if let Some(tab_id) = self.workspace.window(win).and_then(|w| w.active_tab) {
                    return self.update(Message::Detach {
                        window: win,
                        scope: TransferScope::Tab(tab_id),
                        staged: false,
                    });
                }
                Task::none()
            }
            Command::ReattachTab => self.update(Message::ReattachTab(win)),
            Command::RenameTab => {
                if let Some(tab_id) = self.workspace.window(win).and_then(|w| w.active_tab) {
                    return self.update(Message::StartRenameTab(win, tab_id));
                }
                Task::none()
            }
            Command::DetachWorkspace => self.update(Message::Detach {
                window: win,
                scope: TransferScope::AllPanes,
                staged: false,
            }),
            Command::StageTransfer => self.update(Message::Detach {
                window: win,
                scope: TransferScope::AllPanes,
                staged: true,
            }),
            Command::OpenFile => self.update(Message::OpenFilePrompt(win)),
            Command::SaveDocument => {
                if let Some(PaneKind::Editor(did)) = self.focused_pane(win).map(|p| p.kind) {
                    return self.update(Message::SaveDocument(win, did));
                }
                Task::none()
            }
            Command::Find => self.update(Message::Find(win)),
            Command::ZoomIn => {
                self.font_size = (self.font_size + 1.).min(32.);
                Task::none()
            }
            Command::ZoomOut => {
                self.font_size = (self.font_size - 1.).max(9.);
                Task::none()
            }
            Command::ZoomReset => {
                self.font_size = 15.;
                Task::none()
            }
            Command::CloseWindow => self.update(Message::RequestCloseWindow(win)),
            Command::SaveSessionNow => self.update(Message::SaveSessionNow(win)),
            Command::SaveNamedWorkspace => self.update(Message::SaveNamedWorkspacePrompt(win)),
            Command::RestoreNamedWorkspace(name) => {
                self.update(Message::RestoreNamedWorkspace(win, name))
            }
            Command::RetryRecovery => self.update(Message::RetryRecovery(win)),
            Command::AdoptCurrentLayout => self.update(Message::AdoptCurrentLayout(win)),
            Command::ToggleHistoryLogging => self.update(Message::ToggleHistoryLogging(win)),
            Command::AddProfilePrompt => self.update(Message::AddProfilePrompt(win)),
            Command::AddSnippetPrompt => self.update(Message::AddSnippetPrompt(win)),
            Command::SearchHistory => {
                if !self.settings_store.current().sidebar_open {
                    self.persist_settings_mutation(|s| s.sidebar_open = true);
                }
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.sidebar_panel = "history".to_owned();
                }
                self.update(Message::SearchHistoryPrompt(win))
            }
            Command::SearchWorkspace => {
                if !self.settings_store.current().sidebar_open {
                    self.persist_settings_mutation(|s| s.sidebar_open = true);
                }
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.sidebar_panel = "search".to_owned();
                }
                self.update(Message::WorkspaceSearchPrompt(win))
            }
            Command::GitCommitPrompt => {
                if !self.settings_store.current().sidebar_open {
                    self.persist_settings_mutation(|s| s.sidebar_open = true);
                }
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.sidebar_panel = "git".to_owned();
                }
                self.refresh_git_panel(win);
                self.update(Message::GitCommitPrompt(win))
            }
            Command::GitRefresh => {
                self.refresh_git_panel(win);
                Task::none()
            }
            Command::ReplaceInEditor => self.update(Message::ReplacePrompt(win)),
            Command::ToggleBroadcastInput => self.update(Message::ToggleBroadcastInput(win)),
            Command::JumpPrevPrompt => {
                if let Some(PaneKind::Terminal(sid)) = self.focused_pane(win).map(|p| p.kind)
                    && let Some(term) = self.terminals.get_mut(&sid)
                    && term.screen.jump_prompt(true).is_none()
                    && let Some(ui) = self.windows_ui.get_mut(&win)
                {
                    ui.notice = Some("No earlier OSC 133 prompt".to_owned());
                }
                Task::none()
            }
            Command::JumpNextPrompt => {
                if let Some(PaneKind::Terminal(sid)) = self.focused_pane(win).map(|p| p.kind)
                    && let Some(term) = self.terminals.get_mut(&sid)
                    && term.screen.jump_prompt(false).is_none()
                    && let Some(ui) = self.windows_ui.get_mut(&win)
                {
                    ui.notice = Some("No later OSC 133 prompt".to_owned());
                }
                Task::none()
            }
            Command::CopyLastCommandOutput => self.update(Message::CopyLastCommandOutput(win)),
            Command::GoToLine => self.update(Message::GoToLinePrompt(win)),
            Command::ToggleWordWrap => self.update(Message::ToggleEditorWordWrap),
            Command::AddNextOccurrence => {
                let target_doc = self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.modal_editor)
                    .or_else(|| match self.focused_pane(win).map(|p| p.kind) {
                        Some(PaneKind::Editor(did)) => Some(did),
                        _ => None,
                    });
                if let Some(did) = target_doc
                    && let Some(ed) = self.editors.get_mut(&did)
                    && ed.doc.add_next_occurrence()
                {
                    ed.doc.ensure_cursor_visible(ed.visible_lines);
                }
                Task::none()
            }
            Command::AddSshHostPrompt => {
                if !self.settings_store.current().sidebar_open {
                    self.persist_settings_mutation(|s| s.sidebar_open = true);
                }
                let _ = self.update(Message::SelectSidebarPanel(win, "connections".to_owned()));
                self.update(Message::RemoteAddHostPrompt(win))
            }
            Command::DisconnectSftp => self.update(Message::RemoteDisconnectSftp(win)),
            Command::CheckUpdates => self.update(Message::CheckForUpdates(win)),
            Command::OpenSidebarPanel(panel) => {
                if !self.settings_store.current().sidebar_open {
                    self.persist_settings_mutation(|s| s.sidebar_open = true);
                }
                self.update(Message::SelectSidebarPanel(win, panel))
            }
            Command::LaunchProfile(name) => {
                if let Some(id) = self.profile_store.find_by_name(&name).map(|p| p.id.clone()) {
                    return self.update(Message::LaunchShellProfile(win, id));
                }
                Task::none()
            }
            Command::InjectSnippet(name) => {
                if let Some(id) = self.snippet_store.find_by_name(&name).map(|s| s.id.clone()) {
                    return self.update(Message::InjectSnippet(win, id));
                }
                Task::none()
            }
            Command::SelectTheme(id) => self.update(Message::SelectTheme(id)),
        }
    }

    fn set_bar_error(&mut self, win: WindowId, error: String) {
        if let Some(ui) = self.windows_ui.get_mut(&win) {
            ui.bar.set_error(Some(error));
        }
    }

    fn finish_bar_action(
        &mut self,
        win: WindowId,
        result: Result<String, String>,
    ) -> Task<Message> {
        match result {
            Ok(notice) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.notice = Some(notice);
                }
                self.update(Message::CloseBar(win))
            }
            Err(error) => {
                self.set_bar_error(win, error);
                Task::none()
            }
        }
    }

    fn submit_bottom_bar(&mut self, win: WindowId, bar: BottomBar, shift: bool) -> Task<Message> {
        match bar {
            BottomBar::OpenFile { input, .. } => {
                match self.open_file_in_window(win, &input) {
                    Ok((_, task)) => {
                        let close = self.update(Message::CloseBar(win));
                        return Task::batch([close, task]);
                    }
                    Err(err) => {
                        self.set_bar_error(win, err);
                    }
                }
                Task::none()
            }
            BottomBar::Find { .. } => {
                self.run_find(win, shift, false);
                Task::none()
            }
            BottomBar::SaveWorkspace { input, .. } => {
                let snap = self.snapshot_window(win);
                let result = self
                    .session_store
                    .save_named_workspace(&input, snap)
                    .map(|saved| format!("Saved workspace '{saved}'"));
                self.finish_bar_action(win, result)
            }
            BottomBar::AddProfile { input, .. } => {
                let result = parse_profile_prompt(&input)
                    .and_then(|prof| self.profile_store.add_or_update(prof))
                    .map(|saved| format!("Saved profile '{}'", saved.name));
                self.finish_bar_action(win, result)
            }
            BottomBar::AddSnippet { input, .. } => {
                let result = parse_snippet_prompt(&input)
                    .and_then(|(name, content)| {
                        self.snippet_store.add(&name, &content, None, Vec::new())
                    })
                    .map(|saved| format!("Saved snippet '{}'", saved.name));
                self.finish_bar_action(win, result)
            }
            BottomBar::SearchHistory { .. } => {
                self.refresh_history_list();
                self.update(Message::CloseBar(win))
            }
            BottomBar::WorkspaceSearch { .. } => {
                let close = self.update(Message::CloseBar(win));
                let run = self.start_workspace_search(win);
                Task::batch([close, run])
            }
            BottomBar::GitCommit { message, .. } => {
                let result = self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.git.status.as_ref())
                    .ok_or_else(|| "No active Git repository".to_owned())
                    .and_then(|status| {
                        git_commit(&status.repo_root, &message).map_err(|e| e.to_string())
                    })
                    .map(|summary| format!("Committed · {summary}"));
                if result.is_ok() {
                    self.refresh_git_panel(win);
                }
                self.finish_bar_action(win, result)
            }
            BottomBar::Replace { input, .. } => {
                let Some((needle, repl)) = input.split_once("=>") else {
                    self.set_bar_error(win, "Use format: find => replace".to_owned());
                    return Task::none();
                };
                let q = needle.trim();
                let r = repl.trim_start();
                if let Some(PaneKind::Editor(did)) = self.focused_pane(win).map(|p| p.kind)
                    && let Some(ed) = self.editors.get_mut(&did)
                {
                    if shift {
                        let n = ed.doc.replace_all(q, r);
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some(format!("Replaced {n} matches"));
                        }
                        return self.update(Message::CloseBar(win));
                    } else if ed.doc.replace_next(q, r) {
                        ed.doc.ensure_cursor_visible(ed.visible_lines);
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.notice = Some("Replaced match".to_owned());
                        }
                    } else {
                        self.set_bar_error(win, "No matches".to_owned());
                    }
                } else {
                    self.set_bar_error(win, "Focus an editor pane first".to_owned());
                }
                Task::none()
            }
            BottomBar::AddSshHost { edit_id, input, .. } => {
                let existing = edit_id
                    .as_deref()
                    .and_then(|id| self.ssh_host_store.get(id))
                    .cloned();
                let result = parse_ssh_host_prompt(&input, existing.as_ref())
                    .and_then(|h| self.ssh_host_store.upsert(h))
                    .map(|saved| {
                        if let Some(old) = existing
                            && old.profile_fingerprint() != saved.profile_fingerprint()
                        {
                            self.sftp_manager.disconnect(&saved.id);
                            self.temp_secrets.clear_host(&saved.id);
                        }
                        let notice = format!("Saved SSH host '{}'", saved.name);
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.connections.notice = Some(notice.clone());
                            ui.connections.error = None;
                        }
                        notice
                    });
                self.finish_bar_action(win, result)
            }
            BottomBar::GoToLine { input, .. } => {
                let trimmed = input.trim();
                let parsed = if let Some((l, c)) = trimmed.split_once(':') {
                    match (l.trim().parse::<usize>(), c.trim().parse::<usize>()) {
                        (Ok(line), Ok(col)) if line >= 1 && col >= 1 => Ok((line, Some(col))),
                        _ => Err("Use format: line or line:col (1-based)".to_owned()),
                    }
                } else {
                    match trimmed.parse::<usize>() {
                        Ok(line) if line >= 1 => Ok((line, None)),
                        _ => Err("Enter a line number (e.g. 42 or 42:10)".to_owned()),
                    }
                };
                match parsed {
                    Ok((line, col)) => {
                        let target_doc = self
                            .windows_ui
                            .get(&win)
                            .and_then(|u| u.modal_editor)
                            .or_else(|| match self.focused_pane(win).map(|p| p.kind) {
                                Some(PaneKind::Editor(did)) => Some(did),
                                _ => None,
                            });
                        if let Some(did) = target_doc
                            && let Some(ed) = self.editors.get_mut(&did)
                        {
                            ed.doc.goto_line_col(line, col);
                            ed.doc.ensure_cursor_visible(ed.visible_lines);
                            return self.update(Message::CloseBar(win));
                        }
                        self.set_bar_error(win, "Focus an editor pane first".to_owned());
                    }
                    Err(msg) => self.set_bar_error(win, msg),
                }
                Task::none()
            }
            BottomBar::GitCreateBranch { input, .. } => {
                let result = self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.git.status.as_ref().map(|s| s.repo_root.clone()))
                    .ok_or_else(|| "Not in a Git repository".to_owned())
                    .and_then(|root| {
                        git_create_branch(&root, &input, true).map_err(|e| e.to_string())
                    })
                    .map(|()| {
                        self.refresh_git_panel(win);
                        format!("Created & switched to branch '{}'", input.trim())
                    });
                self.finish_bar_action(win, result)
            }
            BottomBar::GitStashPush { input, .. } => {
                let result = self
                    .windows_ui
                    .get(&win)
                    .and_then(|u| u.git.status.as_ref().map(|s| s.repo_root.clone()))
                    .ok_or_else(|| "Not in a Git repository".to_owned())
                    .and_then(|root| {
                        let msg = (!input.trim().is_empty()).then_some(input.trim());
                        git_stash_push(&root, msg, false).map_err(|e| e.to_string())
                    })
                    .map(|summary| {
                        self.refresh_git_panel(win);
                        format!("Git stash · {summary}")
                    });
                self.finish_bar_action(win, result)
            }
            BottomBar::AddSshTunnel { host_id, input, .. } => {
                let result = self
                    .ssh_host_store
                    .get(&host_id)
                    .cloned()
                    .ok_or_else(|| "SSH host not found".to_owned())
                    .and_then(|mut host| {
                        let tid = format!("tun-{}-{}", host.id, now_epoch_ms());
                        let tunnel = SshTunnel::parse_spec(tid, &input)?;
                        let label = tunnel.display_summary();
                        host.tunnels.push(tunnel);
                        self.ssh_host_store.upsert(host)?;
                        if let Some(ui) = self.windows_ui.get_mut(&win) {
                            ui.connections.notice = Some(format!("Added tunnel {label}"));
                            ui.connections.error = None;
                        }
                        Ok(format!("Added tunnel {label}"))
                    });
                self.finish_bar_action(win, result)
            }
            BottomBar::SshSecretPrompt {
                host_id,
                kind,
                save_to_keyring,
                input,
                ..
            } => {
                let secret = SecretString::new(input);
                if secret.is_empty() {
                    self.set_bar_error(win, "Enter a secret value".to_owned());
                    return Task::none();
                }
                let Some(mut host) = self.ssh_host_store.get(&host_id).cloned() else {
                    return self.update(Message::CloseBar(win));
                };
                if save_to_keyring {
                    match self.keyring.store(&host.id, kind, &secret) {
                        Ok(()) => {
                            host.has_keyring_secret = true;
                            let _ = self.ssh_host_store.upsert(host.clone());
                            if let Some(ui) = self.windows_ui.get_mut(&win) {
                                ui.connections.notice = Some(format!(
                                    "Stored {} in OS keyring ({})",
                                    kind.as_str(),
                                    vet_remote::KEYRING_SERVICE
                                ));
                                ui.connections.error = None;
                            }
                            self.update(Message::CloseBar(win))
                        }
                        Err(err) => {
                            self.set_bar_error(win, err.to_string());
                            Task::none()
                        }
                    }
                } else {
                    self.temp_secrets
                        .stage(&host.id, &host.profile_fingerprint(), kind, secret);
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.connections.notice = Some(format!(
                            "Staged one-shot {} for next {} connect",
                            kind.as_str(),
                            host.name
                        ));
                        ui.connections.error = None;
                    }
                    self.update(Message::CloseBar(win))
                }
            }
            BottomBar::SftpUpload { input, .. } => self.start_sftp_upload(win, &input),
            BottomBar::None => Task::none(),
        }
    }

    fn handle_key(&mut self, win: WindowId, event: keyboard::Event) -> Task<Message> {
        match event {
            keyboard::Event::ModifiersChanged(m) => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.modifiers = m;
                }
                Task::none()
            }
            keyboard::Event::KeyPressed {
                key,
                modified_key,
                physical_key,
                modifiers,
                text,
                ..
            } => {
                if let Some(ui) = self.windows_ui.get_mut(&win) {
                    ui.modifiers = modifiers;
                }
                let ctrl = modifiers.control() && !modifiers.alt();
                let alt = modifiers.alt();
                let shift = modifiers.shift();
                let key_ref = key.as_ref();

                // 1. Staged transfer destination window controls.
                if let Some(xfer_id) = self.windows_ui.get(&win).and_then(|u| u.staged_transfer) {
                    return match key_ref {
                        Key::Named(Named::Enter) => self.update(Message::CommitTransfer(xfer_id)),
                        Key::Named(Named::Escape) => self.update(Message::CancelTransfer(xfer_id)),
                        _ => Task::none(),
                    };
                }

                // 2. Dirty-close modal confirmation prompt.
                if self.windows_ui.get(&win).is_some_and(|u| u.dirty_close) {
                    return match key_ref {
                        Key::Character("s" | "S") | Key::Named(Named::Enter) => {
                            self.update(Message::ConfirmSaveAndClose(win))
                        }
                        Key::Character("d" | "D") => self.update(Message::ConfirmDiscardClose(win)),
                        Key::Named(Named::Escape) => self.update(Message::CancelDirtyClose(win)),
                        _ => Task::none(),
                    };
                }

                // 2b. Command Palette / Quick Open modal (captures all keys cleanly).
                if self
                    .windows_ui
                    .get(&win)
                    .is_some_and(|u| u.palette.is_some())
                {
                    return self.handle_palette_key(win, key_ref, modifiers, text.as_deref());
                }

                // 2b2. Floating Modal Editor overlay.
                if let Some(did) = self.windows_ui.get(&win).and_then(|u| u.modal_editor) {
                    if matches!(key_ref, Key::Named(Named::Escape)) {
                        return self.update(Message::CloseModalEditor(win));
                    }
                    return self.handle_editor_key(win, did, key_ref, modifiers, text.as_deref());
                }

                // 2c. Inline tab rename input.
                if self
                    .windows_ui
                    .get(&win)
                    .is_some_and(|u| u.renaming_tab.is_some())
                {
                    return match key_ref {
                        Key::Named(Named::Enter) => self.update(Message::CommitRenameTab(win)),
                        Key::Named(Named::Escape) => self.update(Message::CancelRenameTab(win)),
                        Key::Character("a" | "A") if ctrl => {
                            if let Some(ui) = self.windows_ui.get_mut(&win)
                                && let Some(r) = &mut ui.renaming_tab
                            {
                                r.select_all = true;
                            }
                            Task::none()
                        }
                        Key::Character("u" | "U") if ctrl => {
                            if let Some(ui) = self.windows_ui.get_mut(&win)
                                && let Some(r) = &mut ui.renaming_tab
                            {
                                r.draft.clear();
                                r.select_all = false;
                            }
                            Task::none()
                        }
                        Key::Named(Named::Backspace) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win)
                                && let Some(r) = &mut ui.renaming_tab
                            {
                                if r.select_all || ctrl {
                                    r.draft.clear();
                                    r.select_all = false;
                                } else {
                                    r.draft.pop();
                                }
                            }
                            Task::none()
                        }
                        Key::Named(
                            Named::ArrowLeft | Named::ArrowRight | Named::Home | Named::End,
                        ) => {
                            if let Some(ui) = self.windows_ui.get_mut(&win)
                                && let Some(r) = &mut ui.renaming_tab
                            {
                                r.select_all = false;
                            }
                            Task::none()
                        }
                        _ if !ctrl && !alt => {
                            if let Some(s) = text {
                                let printable: String =
                                    s.chars().filter(|c| !c.is_control()).collect();
                                if !printable.is_empty()
                                    && let Some(ui) = self.windows_ui.get_mut(&win)
                                    && let Some(r) = &mut ui.renaming_tab
                                {
                                    if r.select_all {
                                        r.draft.clear();
                                        r.select_all = false;
                                    }
                                    r.draft.push_str(&printable);
                                }
                            }
                            Task::none()
                        }
                        _ => Task::none(),
                    };
                }

                // Cancel active pointer drags on Escape.
                if matches!(key_ref, Key::Named(Named::Escape))
                    && self
                        .windows_ui
                        .get(&win)
                        .is_some_and(|u| u.tab_drag.is_some() || u.sidebar_drag.is_some())
                {
                    if let Some(ui) = self.windows_ui.get_mut(&win) {
                        ui.tab_drag = None;
                        ui.sidebar_drag = None;
                    }
                    return Task::none();
                }

                // 3. The active prompt consumes all keys, including unbound shortcuts.
                if let Some(ui) = self.windows_ui.get_mut(&win)
                    && !matches!(ui.bar, BottomBar::None)
                {
                    return match (key_ref, &mut ui.bar) {
                        (Key::Named(Named::Escape), _) => self.update(Message::CloseBar(win)),
                        (Key::Named(Named::Enter), bar) => {
                            let bar = bar.clone();
                            self.submit_bottom_bar(win, bar, shift)
                        }
                        (Key::Named(Named::F3), BottomBar::Find { .. }) => {
                            self.run_find(win, shift, false);
                            Task::none()
                        }
                        (
                            Key::Named(Named::Tab),
                            BottomBar::SshSecretPrompt {
                                save_to_keyring, ..
                            },
                        ) => {
                            *save_to_keyring = !*save_to_keyring;
                            Task::none()
                        }
                        (Key::Named(Named::Backspace), _) => {
                            self.edit_bottom_bar(win, BarEdit::Backspace);
                            Task::none()
                        }
                        _ => {
                            if let Some(s) = text {
                                self.insert_text(win, &s, false);
                            }
                            Task::none()
                        }
                    };
                }

                // 4. Configurable focus-aware keybindings (defaults + config.json5 overrides).
                let sidebar_focused = self.settings_store.current().sidebar_open
                    && self.windows_ui.get(&win).is_some_and(|u| u.sidebar_focused);
                let focus_ctx = if sidebar_focused {
                    None
                } else {
                    self.focused_pane(win).map(|p| match p.kind {
                        PaneKind::Terminal(_) => FocusContext::Terminal,
                        PaneKind::Editor(_) => FocusContext::Editor,
                    })
                };
                if let Some(stroke) = iced_key_to_stroke(&key_ref, physical_key, modifiers)
                    && let Some(cmd) = self.keymap.resolve(&stroke, focus_ctx)
                {
                    return self.execute_command(win, cmd);
                }
                if ctrl && !shift && !alt {
                    let digit_idx = match key_ref {
                        Key::Character(
                            d @ ("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"),
                        ) => Some(d.as_bytes()[0].saturating_sub(b'1') as usize),
                        _ => match physical_key {
                            Physical::Code(Code::Digit1) => Some(0),
                            Physical::Code(Code::Digit2) => Some(1),
                            Physical::Code(Code::Digit3) => Some(2),
                            Physical::Code(Code::Digit4) => Some(3),
                            Physical::Code(Code::Digit5) => Some(4),
                            Physical::Code(Code::Digit6) => Some(5),
                            Physical::Code(Code::Digit7) => Some(6),
                            Physical::Code(Code::Digit8) => Some(7),
                            Physical::Code(Code::Digit9) => Some(8),
                            _ => None,
                        },
                    };
                    if let Some(idx) = digit_idx {
                        if self.workspace.select_tab_index(win, idx).is_some() {
                            self.on_tab_switched(win);
                        }
                        return Task::none();
                    }
                }

                // 4b. Sidebar keyboard navigation while the sidebar has focus.
                if sidebar_focused {
                    if !ctrl && !alt {
                        match key_ref {
                            Key::Named(Named::ArrowUp | Named::ArrowLeft) => {
                                return self.step_sidebar_panel(win, -1);
                            }
                            Key::Named(Named::ArrowDown | Named::ArrowRight) => {
                                return self.step_sidebar_panel(win, 1);
                            }
                            Key::Named(Named::Escape) => {
                                if let Some(ui) = self.windows_ui.get_mut(&win) {
                                    ui.sidebar_focused = false;
                                }
                                return Task::none();
                            }
                            _ => {}
                        }
                    }
                    return Task::none();
                }

                // 5. Route once to focused pane (editor or terminal).
                let Some(pane) = self.focused_pane(win) else {
                    return Task::none();
                };
                match pane.kind {
                    PaneKind::Editor(did) => {
                        self.handle_editor_key(win, did, key_ref, modifiers, text.as_deref())
                    }
                    PaneKind::Terminal(sid) => self.handle_terminal_key(
                        win,
                        sid,
                        key_ref,
                        modified_key.as_ref(),
                        modifiers,
                        text.as_deref(),
                    ),
                }
            }
            _ => Task::none(),
        }
    }

    fn handle_editor_key(
        &mut self,
        win: WindowId,
        did: DocumentId,
        key: Key<&str>,
        modifiers: Modifiers,
        text: Option<&str>,
    ) -> Task<Message> {
        let owns = self.workspace.is_document_owner(win, did)
            || self
                .windows_ui
                .get(&win)
                .is_some_and(|u| u.modal_editor == Some(did));
        if !owns {
            return Task::none();
        }
        let ctrl = modifiers.control() && !modifiers.alt();
        let shift = modifiers.shift();

        match key {
            Key::Character("s" | "S") if ctrl => return self.save_document(did),
            Key::Character("z" | "Z") if ctrl && shift => {
                if let Some(ed) = self.editors.get_mut(&did) {
                    ed.doc.redo();
                    ed.doc.ensure_cursor_visible(ed.visible_lines);
                }
                return Task::none();
            }
            Key::Character("z" | "Z") if ctrl => {
                if let Some(ed) = self.editors.get_mut(&did) {
                    ed.doc.undo();
                    ed.doc.ensure_cursor_visible(ed.visible_lines);
                }
                return Task::none();
            }
            Key::Character("y" | "Y") if ctrl => {
                if let Some(ed) = self.editors.get_mut(&did) {
                    ed.doc.redo();
                    ed.doc.ensure_cursor_visible(ed.visible_lines);
                }
                return Task::none();
            }
            Key::Character("a" | "A") if ctrl => {
                if let Some(ed) = self.editors.get_mut(&did) {
                    ed.doc.select_all();
                }
                return Task::none();
            }
            Key::Character("c" | "C") if ctrl => {
                if let Some(selected) = self.editors.get(&did).and_then(|e| e.doc.selected_text()) {
                    let _ = self.clipboard_store.capture(&selected);
                    return clipboard::write(selected);
                }
                return Task::none();
            }
            Key::Character("x" | "X") if ctrl => {
                if let Some(ed) = self.editors.get_mut(&did)
                    && let Some(selected) = ed.doc.selected_text()
                {
                    ed.doc.backspace();
                    ed.doc.ensure_cursor_visible(ed.visible_lines);
                    let _ = self.clipboard_store.capture(&selected);
                    return clipboard::write(selected);
                }
                return Task::none();
            }
            Key::Character("v" | "V") if ctrl => {
                return clipboard::read().map(move |data| Message::Paste(win, data));
            }
            _ => {}
        }

        let Some(ed) = self.editors.get_mut(&did) else {
            return Task::none();
        };
        match key {
            Key::Named(Named::Escape) if ed.doc.has_extra_cursors() => {
                ed.doc.clear_extra_cursors();
                return Task::none();
            }
            Key::Named(Named::ArrowLeft) if ctrl => ed.doc.move_word_left(shift),
            Key::Named(Named::ArrowRight) if ctrl => ed.doc.move_word_right(shift),
            Key::Named(Named::ArrowLeft) => ed.doc.move_left(shift),
            Key::Named(Named::ArrowRight) => ed.doc.move_right(shift),
            Key::Named(Named::ArrowUp) => ed.doc.move_up(shift),
            Key::Named(Named::ArrowDown) => ed.doc.move_down(shift),
            Key::Named(Named::Home) if ctrl => ed.doc.move_doc_start(shift),
            Key::Named(Named::End) if ctrl => ed.doc.move_doc_end(shift),
            Key::Named(Named::Home) => ed.doc.move_line_start(shift),
            Key::Named(Named::End) => ed.doc.move_line_end(shift),
            Key::Named(Named::PageUp) => {
                let step = ed.visible_lines.saturating_sub(2).max(1) as isize;
                ed.doc.move_page(-step, shift);
            }
            Key::Named(Named::PageDown) => {
                let step = ed.visible_lines.saturating_sub(2).max(1) as isize;
                ed.doc.move_page(step, shift);
            }
            Key::Named(Named::Enter) => ed.doc.insert_newline(),
            Key::Named(Named::Tab) => {
                // Accept inline completion before indentation.
                if !ed.doc.accept_completion() {
                    ed.doc.insert_tab();
                }
            }
            Key::Named(Named::Backspace) => ed.doc.backspace(),
            Key::Named(Named::Delete) => ed.doc.delete(),
            _ if !ctrl && !modifiers.alt() => {
                if let Some(s) = text {
                    let printable: String = s.chars().filter(|c| !c.is_control()).collect();
                    if !printable.is_empty() {
                        ed.doc.insert_text(&printable);
                        ed.notice = None;
                    }
                }
            }
            _ => {}
        }
        ed.doc.ensure_cursor_visible(ed.visible_lines);
        Task::none()
    }

    fn handle_terminal_key(
        &mut self,
        win: WindowId,
        sid: SessionId,
        key: Key<&str>,
        modified_key: Key<&str>,
        modifiers: Modifiers,
        text: Option<&str>,
    ) -> Task<Message> {
        if !self.workspace.is_session_owner(win, sid) {
            return Task::none();
        }
        self.hibernation.touch(sid);
        let ctrl = modifiers.control() && !modifiers.alt();
        let shift = modifiers.shift();

        match key {
            Key::Character("c" | "C") if ctrl && shift => {
                if let Some(selected) = self
                    .terminals
                    .get(&sid)
                    .and_then(|t| t.screen.term.selection_to_string())
                {
                    let _ = self.clipboard_store.capture(&selected);
                    return clipboard::write(selected);
                }
            }
            Key::Character("v" | "V") if ctrl && shift => {
                return clipboard::read().map(move |data| Message::Paste(win, data));
            }
            Key::Named(Named::Insert) if shift => {
                return clipboard::read().map(move |data| Message::Paste(win, data));
            }
            Key::Named(Named::Enter)
                if self
                    .terminals
                    .get(&sid)
                    .is_some_and(|t| t.session.is_none()) =>
            {
                return self.update(Message::RestartTerminal(win, sid));
            }
            _ if self
                .terminals
                .get(&sid)
                .is_some_and(|t| t.session.is_none()) => {}
            Key::Named(Named::PageUp) if shift => {
                if let Some(t) = self.terminals.get_mut(&sid) {
                    t.screen.term.scroll_display(Scroll::PageUp);
                }
            }
            Key::Named(Named::PageDown) if shift => {
                if let Some(t) = self.terminals.get_mut(&sid) {
                    t.screen.term.scroll_display(Scroll::PageDown);
                }
            }
            _ => {
                let encoded = self.terminals.get(&sid).and_then(|term| {
                    input::encode(key, modified_key, modifiers, text, *term.screen.term.mode())
                });
                if let Some(data) = encoded {
                    self.send_terminal_input(win, sid, data);
                }
            }
        }
        Task::none()
    }

    pub fn view(&self, iced_id: window::Id) -> Element<'_, Message> {
        let Some(&win) = self.iced_to_win.get(&iced_id) else {
            return container(text("Closing…")).center(Fill).into();
        };
        let ui = self.windows_ui.get(&win);
        let p = &self.palette;

        // Pending staged-transfer destination window view.
        if let Some(xfer_id) = ui.and_then(|u| u.staged_transfer) {
            let bg = to_iced(p.background);
            let accent = to_iced(p.accent);
            return column![
                Element::new(KeyTrap { window: win }),
                container(
                    column![
                        text("Pending Workspace Transfer").size(20).color(accent),
                        text(
                            "Source still owns the live terminal and unsaved editor until committed."
                        )
                        .size(14),
                        row![
                            button(text("Commit Transfer  ↵").size(14))
                                .on_press(Message::CommitTransfer(xfer_id)),
                            button(text("Cancel  Esc").size(14))
                                .style(button::secondary)
                                .on_press(Message::CancelTransfer(xfer_id)),
                        ]
                        .spacing(12)
                    ]
                    .spacing(14)
                    .align_x(iced::Center)
                )
                .center(Fill)
                .style(move |_| container::Style {
                    background: Some(bg.into()),
                    ..Default::default()
                })
            ]
            .into();
        }

        // Floating Modal Editor overlay (`editorMode: "modal"`).
        if let Some(u) = ui
            && let Some(did) = u.modal_editor
        {
            return self.view_editor_modal(win, did, u.focused_os);
        }

        // Settings & Custom Theme Editor overlay.
        if let Some(u) = ui
            && u.settings_open
        {
            let cfg_path = display_home_path(self.settings_store.path());
            return view_settings(
                win,
                self.settings_store.current(),
                p,
                &self.keymap,
                u.settings_tab,
                &u.custom_draft,
                u.window_size.width,
                &cfg_path,
                self.settings_store.last_error(),
            );
        }

        let Some(state) = self.workspace.window(win) else {
            return container(text("Empty window")).center(Fill).into();
        };
        let settings = self.settings_store.current();
        let os_focused = ui.is_none_or(|u| u.focused_os);
        let modal_open = ui.is_some_and(|u| {
            u.palette.is_some()
                || u.preview_modal.is_some()
                || u.git.diff.is_some()
                || u.help_overlay.is_some()
                || u.context_menu.is_some()
        });
        let sidebar_focused = settings.sidebar_open && ui.is_some_and(|u| u.sidebar_focused);
        let renaming_tab = ui.is_some_and(|u| u.renaming_tab.is_some());
        let pane_os_focused = os_focused && !sidebar_focused && !renaming_tab && !modal_open;
        let has_active_tab = state.active_tab().is_some();
        let workspace_area: Element<'_, Message> = if let Some(active_tab) = state.active_tab() {
            let show_pane_headers = active_tab.pane_count() > 1
                || active_tab
                    .panes()
                    .iter()
                    .any(|p| matches!(p.kind, PaneKind::Editor(_)));

            let body = self.view_split_node(
                win,
                active_tab,
                &active_tab.root,
                Vec::new(),
                1.0,
                pane_os_focused,
                show_pane_headers,
            );
            let tab_drag = ui.and_then(|u| u.tab_drag.as_ref());
            let any_tab_drag = tab_drag.is_some();
            let drag_is_active = tab_drag.is_some_and(|d| d.active);
            let can_split = tab_drag.is_some_and(|d| d.tab_id != active_tab.id);
            let split_zone = tab_drag.and_then(|d| d.split_zone);
            let body: Element<'_, Message> = SplitDropTarget::new(
                body,
                any_tab_drag,
                drag_is_active,
                can_split,
                split_zone,
                to_iced(p.accent),
                to_iced(p.foreground),
                to_iced(p.mantle()),
                move |zone| Message::TabDragSplitZone(win, zone),
                Message::TabDragEnd(win),
            )
            .into();
            match settings.tab_bar_position {
                TabBarPosition::Top => body,
                TabBarPosition::Left => {
                    row![self.view_vertical_tab_bar(win, state, ui), body].into()
                }
                TabBarPosition::Right => {
                    row![body, self.view_vertical_tab_bar(win, state, ui)].into()
                }
            }
        } else {
            let bg = to_iced(p.background);
            let accent = to_iced(p.accent);
            let muted = to_iced(p.muted());
            column![
                Element::new(KeyTrap { window: win }),
                container(
                    column![
                        text("Empty workspace").size(18).color(accent),
                        text("Press Ctrl+Shift+T to open a terminal or Ctrl+O to open a file.")
                            .size(13)
                            .color(muted),
                        button(text("New Terminal  Ctrl+Shift+T").size(13))
                            .on_press(Message::NewTab(win)),
                    ]
                    .spacing(12)
                    .align_x(iced::Center),
                )
                .center(Fill)
                .style(move |_| container::Style {
                    background: Some(bg.into()),
                    ..Default::default()
                }),
            ]
            .into()
        };

        let main_area: Element<'_, Message> = if settings.sidebar_open
            && let Some(u) = ui
        {
            let sidebar_drag_view = u.sidebar_drag.as_ref().map(|d| SidebarDragView {
                panel_id: d.panel_id.as_str(),
                start_pos: d.start_pos,
                active: d.active,
                target_index: d.target_index,
            });
            let sidebar_width = self
                .sidebar_width_drag
                .unwrap_or_else(|| f32::from(settings.sidebar_width))
                .clamp(200.0, (u.window_size.width - 200.0).clamp(200.0, 600.0));
            let sidebar = view_sidebar(
                win,
                settings,
                p,
                u.sidebar_panel.as_str(),
                sidebar_focused,
                sidebar_width,
                sidebar_drag_view,
                &SidebarData {
                    browser: &u.browser,
                    search: &u.search,
                    git: &u.git,
                    scripts: &u.scripts,
                    docker: &u.docker,
                    ports: &u.ports,
                    system: &self.system_state,
                    ssh_hosts: self.ssh_host_store.hosts(),
                    ssh_hosts_error: self.ssh_host_store.last_error(),
                    active_tunnels: &self.active_tunnels_cache,
                    connections: &u.connections,
                    named_workspaces: self.session_store.named_workspaces(),
                    profiles: self.profile_store.profiles(),
                    profiles_error: self.profile_store.last_error(),
                    snippets: self.snippet_store.snippets(),
                    clipboard: self.clipboard_store.entries(),
                    history_sessions: &self.history_sessions,
                    history_query: &self.history_query,
                    history_logging: settings.history_logging_enabled,
                    history_error: self.history_error.as_deref(),
                    history_viewer: self.history_viewer.as_ref(),
                },
            );
            let sidebar: Element<'_, Message> =
                ResizableSidebar::new(sidebar, settings.sidebar_placement, *p).into();
            match settings.sidebar_placement {
                SidebarPlacement::Left => row![sidebar, workspace_area].height(Fill).into(),
                SidebarPlacement::Right => row![workspace_area, sidebar].height(Fill).into(),
            }
        } else {
            workspace_area
        };

        let bar = self.view_bottom_bar(win, state, ui);
        let is_fullscreen = ui.is_some_and(|u| u.fullscreen);
        let show_detached_bar = ui.is_some_and(|u| u.detached_from.is_some())
            && self.reattach_target_window(win).is_some();
        let mut root_col = column![];
        if os_focused && (sidebar_focused || renaming_tab) && has_active_tab {
            root_col = root_col.push(Element::new(KeyTrap { window: win }));
        }
        if !is_fullscreen {
            root_col = root_col.push(view_title_bar(
                win,
                p,
                ui.map_or(1000.0, |u| u.window_size.width),
            ));
        }
        if show_detached_bar {
            root_col = root_col.push(view_detached_bar(win, p));
        }
        if settings.tab_bar_position == TabBarPosition::Top && !state.tabs.is_empty() {
            root_col = root_col.push(self.view_tab_bar(win, state, ui));
        }
        if let Some(recovery) = &self.pending_recovery {
            let warn_bg = to_iced(p.surface());
            let warn_fg = to_iced(p.ansi[3]);
            let mut msg = format!("Restore failed · {} · Autosave paused", recovery.error);
            if msg.chars().count() > 86 {
                msg = msg.chars().take(85).collect::<String>() + "…";
            }
            let banner = container(
                row![
                    text(msg)
                        .size(12)
                        .color(warn_fg)
                        .width(Fill)
                        .wrapping(iced::advanced::text::Wrapping::None),
                    button(text("Retry").size(11))
                        .style(primary_btn(*p))
                        .padding([4, 10])
                        .on_press(Message::RetryRecovery(win)),
                    button(text("Adopt Current Layout").size(11))
                        .style(secondary_btn(*p))
                        .padding([4, 10])
                        .on_press(Message::AdoptCurrentLayout(win)),
                ]
                .spacing(10)
                .align_y(iced::Center),
            )
            .width(Fill)
            .height(34)
            .padding([0, 12])
            .center_y(34)
            .style(move |_| container::Style {
                background: Some(warn_bg.into()),
                ..Default::default()
            });
            root_col = root_col.push(banner);
        } else if let Some(pending) = ui.and_then(|u| u.pending_osc_edit.as_ref()) {
            let warn_bg = to_iced(p.surface());
            let warn_fg = to_iced(p.ansi[3]);
            let banner = container(
                row![
                    text(format!(
                        "Terminal requested editing {} ({})",
                        display_home_path(&pending.path),
                        pending.reason
                    ))
                    .size(12)
                    .color(warn_fg)
                    .width(Fill)
                    .wrapping(iced::advanced::text::Wrapping::None),
                    button(text("Open").size(11))
                        .style(primary_btn(*p))
                        .padding([4, 10])
                        .on_press(Message::ConfirmOscEdit(win)),
                    button(text("Dismiss").size(11))
                        .style(secondary_btn(*p))
                        .padding([4, 10])
                        .on_press(Message::DismissOscEdit(win)),
                ]
                .spacing(10)
                .align_y(iced::Center),
            )
            .width(Fill)
            .height(34)
            .padding([0, 12])
            .center_y(34)
            .style(move |_| container::Style {
                background: Some(warn_bg.into()),
                ..Default::default()
            });
            root_col = root_col.push(banner);
        }
        let base_view: Element<'_, Message> = root_col.push(main_area).push(bar).into();

        // Layer floating overlays over the live workspace with a translucent scrim.
        if let Some(u) = ui
            && let Some(pal) = &u.palette
        {
            let items = self.palette_items_for(win);
            let overlay: Element<'_, Message> = column![
                Element::new(KeyTrap { window: win }),
                view_palette(win, pal, &items, p, u.window_size),
            ]
            .into();
            return stack![base_view, overlay].into();
        }
        if let Some(u) = ui
            && let Some(modal) = &u.preview_modal
        {
            return stack![base_view, view_preview_modal(win, modal, p)].into();
        }
        if let Some(u) = ui
            && let Some(diff) = &u.git.diff
        {
            let repo_root = u
                .git
                .status
                .as_ref()
                .map(|s| s.repo_root.as_path())
                .unwrap_or(u.browser.root.as_path());
            return stack![base_view, view_diff_overlay(win, diff, repo_root, p)].into();
        }
        if let Some(u) = ui
            && let Some(kind) = u.help_overlay
        {
            let cfg_path = display_home_path(self.settings_store.path());
            let st_path = display_home_path(&self.state_path);
            let overlay = view_help_overlay(
                win,
                kind,
                p,
                &self.settings_store.current().theme,
                &cfg_path,
                &st_path,
                &self.update_ui,
            );
            return stack![base_view, overlay].into();
        }

        if let Some(u) = ui
            && let Some(menu) = u.context_menu
        {
            let can_extract = state.active_tab().is_some_and(|t| t.pane_count() > 1);
            let menu_el = view_context_menu(
                win,
                menu,
                u.window_size,
                settings.tab_bar_position,
                settings.sidebar_placement,
                can_extract,
                p,
            );
            return stack![base_view, menu_el].into();
        }

        base_view
    }

    fn view_editor_modal(
        &self,
        win: WindowId,
        did: DocumentId,
        os_focused: bool,
    ) -> Element<'_, Message> {
        let p = &self.palette;
        let bg = to_iced(p.background);
        let mantle = to_iced(p.mantle());
        let border = to_iced(p.border());
        let accent = to_iced(p.accent);
        let fg = to_iced(p.foreground);
        let muted = to_iced(p.muted());
        let warn = to_iced(p.ansi[3]);

        let Some(ed) = self.editors.get(&did) else {
            return container(text("Missing editor")).center(Fill).into();
        };
        let dirty = ed.doc.is_dirty();
        let (line, col) = ed.doc.cursor_line_col_1based();
        let dummy_pane = self
            .focused_pane(win)
            .map(|pane| pane.id)
            .unwrap_or(PaneId::new(0));

        let hdr = row![
            text(if dirty { "●" } else { "○" })
                .size(10)
                .color(if dirty { warn } else { accent }),
            text(ed.display_title())
                .font(Font::MONOSPACE)
                .size(13)
                .color(fg),
            text(format!("Ln {line}, Col {col}")).size(11).color(muted),
            space::horizontal(),
            button(text("Save").size(11))
                .style(button::secondary)
                .padding([3, 8])
                .on_press(Message::SaveDocument(win, did)),
            button(text("Split").size(11))
                .style(button::secondary)
                .padding([3, 8])
                .on_press(Message::PromoteModalEditor(win, EditorOpenMode::Split)),
            button(text("Tab").size(11))
                .style(button::secondary)
                .padding([3, 8])
                .on_press(Message::PromoteModalEditor(win, EditorOpenMode::Tab)),
            button(text("Window").size(11))
                .style(button::secondary)
                .padding([3, 8])
                .on_press(Message::PromoteModalEditor(win, EditorOpenMode::Window)),
            button(text("Close  Esc").size(11))
                .padding([3, 8])
                .on_press(Message::CloseModalEditor(win)),
        ]
        .spacing(8)
        .align_y(iced::Center);

        let editor_body: Element<'_, Message> = Element::new(EditorSurface {
            window: win,
            pane: dummy_pane,
            doc_id: did,
            editor: ed,
            focused: os_focused,
            word_wrap: self.settings_store.current().editor_word_wrap,
            font_size: self.font_size,
            palette: *p,
        });

        let card = container(column![
            container(hdr).width(Fill).padding([10, 14]),
            container(space::horizontal())
                .width(Fill)
                .height(1)
                .style(move |_| container::Style {
                    background: Some(border.into()),
                    ..Default::default()
                }),
            editor_body,
        ])
        .width(Fill)
        .height(Fill)
        .style(move |_| container::Style {
            background: Some(mantle.into()),
            border: iced::Border {
                color: border,
                width: 1.0,
                radius: 6.0.into(),
            },
            ..Default::default()
        });

        container(card)
            .width(Fill)
            .height(Fill)
            .padding(16)
            .style(move |_| container::Style {
                background: Some(bg.into()),
                ..Default::default()
            })
            .into()
    }

    fn tab_base_label(&self, tab: &TabState, index: usize) -> String {
        if let Some(custom) = &tab.label {
            return custom.clone();
        }
        match tab.focused_pane().map(|p| p.kind) {
            Some(PaneKind::Editor(did)) => self
                .editors
                .get(&did)
                .map(EditorPane::display_title)
                .unwrap_or_else(|| format!("Tab {}", index + 1)),
            Some(PaneKind::Terminal(sid)) => self
                .terminals
                .get(&sid)
                .map(|t| t.navigation_title(t.last_cwd.as_deref().unwrap_or(&t.launch.cwd), false))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("Tab {}", index + 1)),
            None => format!("Tab {}", index + 1),
        }
    }

    fn tab_label(&self, tab: &TabState, index: usize) -> String {
        let base = self.tab_base_label(tab, index);
        let count = tab.pane_count();
        if count > 1 {
            format!("{base} + {}", count - 1)
        } else {
            base
        }
    }

    fn view_tab_cells<'a>(
        &'a self,
        win: WindowId,
        state: &'a vet_core::WindowState,
        ui: Option<&'a WindowUi>,
        range: std::ops::Range<usize>,
        max_width: f32,
    ) -> impl Iterator<Item = Element<'a, Message>> + 'a {
        let p = &self.palette;
        let mantle = to_iced(p.mantle());
        let bg_active = to_iced(p.background);
        let surface = to_iced(p.surface());
        let border = to_iced(p.border());
        let accent = to_iced(p.accent);
        let fg = to_iced(p.foreground);
        let muted = to_iced(p.muted());
        let warn = to_iced(p.ansi[3]);
        let sel_bg = to_iced(p.selection);
        let tab_drag = ui.and_then(|u| u.tab_drag.as_ref());
        let drag_from_idx = tab_drag.and_then(|d| state.tabs.iter().position(|t| t.id == d.tab_id));
        let renaming = ui.and_then(|u| u.renaming_tab.as_ref());

        let vertical = self.settings_store.current().tab_bar_position != TabBarPosition::Top;
        range.map(move |idx| {
            let tab = &state.tabs[idx];
            let active = state.active_tab == Some(tab.id);
            let dirty = self.tab_has_dirty_docs(tab);
            let alerted = !active && self.tab_has_unread_alert(tab);
            let hibernated = !active && self.tab_is_hibernated(tab);
            let rename = renaming.filter(|r| r.tab_id == tab.id);
            let full_label = self.tab_label(tab, idx);
            let chrome_width = if dirty || alerted || hibernated {
                74.0
            } else {
                58.0
            };
            let label_limit = ((max_width - chrome_width) / 8.0).clamp(4.0, 22.0) as usize;
            let label = truncate_tab_label(&full_label, label_limit);
            let display_chars = if vertical {
                0
            } else if let Some(r) = rename {
                r.draft.chars().count().max(10)
            } else {
                label.chars().count()
            };
            let label_color = if active { fg } else { muted };
            let tab_bg = if active { bg_active } else { mantle };
            let bar_color = if active {
                accent
            } else {
                iced::Color::TRANSPARENT
            };
            let is_drag_source = tab_drag.is_some_and(|d| d.tab_id == tab.id);
            let is_active_drag = tab_drag.is_some_and(|d| d.active);
            let drop_indicator = if let Some(d) = tab_drag
                && d.active
                && d.target_index == Some(idx)
                && let Some(from) = drag_from_idx
                && from != idx
            {
                let edge = match (vertical, from < idx) {
                    (true, true) => DropEdge::Bottom,
                    (true, false) => DropEdge::Top,
                    (false, true) => DropEdge::Right,
                    (false, false) => DropEdge::Left,
                };
                Some((edge, accent))
            } else {
                None
            };

            let center_el: Element<'_, Message> = if let Some(r) = rename {
                let text_bg = if r.select_all && !r.draft.is_empty() {
                    Some(sel_bg.into())
                } else {
                    None
                };
                let draft_display = prompt_tail(&r.draft, label_limit);
                container(
                    container(
                        text(draft_display)
                            .size(12)
                            .color(fg)
                            .wrapping(iced::advanced::text::Wrapping::None),
                    )
                    .padding([2, 4])
                    .style(move |_| container::Style {
                        background: text_bg,
                        border: iced::Border {
                            radius: 2.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
                )
                .width(Fill)
                .height(Fill)
                .padding(if vertical { [4, 6] } else { [3, 8] })
                .align_y(iced::Center)
                .style(move |_| container::Style {
                    background: Some(bg_active.into()),
                    border: iced::Border {
                        color: accent,
                        width: 1.0,
                        radius: 4.0.into(),
                    },
                    ..Default::default()
                })
                .into()
            } else {
                let mut title_row = row![].spacing(6).align_y(iced::Center);
                if dirty {
                    title_row = title_row.push(text("●").size(9).color(warn));
                } else if alerted {
                    title_row = title_row.push(text("◉").size(10).color(accent));
                } else if hibernated {
                    title_row = title_row.push(text("☾").size(11).color(muted));
                }
                title_row = title_row.push(
                    text(label)
                        .size(13)
                        .color(label_color)
                        .wrapping(iced::advanced::text::Wrapping::None),
                );
                let tid = tab.id;
                let tile = DragTile::new(
                    container(title_row.clip(true))
                        .width(Fill)
                        .height(Fill)
                        .padding([0, if vertical { 10 } else { 12 }])
                        .align_y(iced::Center),
                )
                .width(Fill)
                .height(Fill)
                .hover_bg((!active).then_some(surface))
                .on_press(move |pos| Message::TabDragPress(win, tid, pos))
                .on_right_press(move |pos| {
                    Message::OpenContextMenu(win, pos, ContextMenuKind::TabBar { tab: Some(tid) })
                })
                .on_double_click(Message::StartRenameTab(win, tid))
                .drag_context(
                    tab_drag.map(|d| d.start_pos),
                    is_drag_source,
                    move |pos| Message::TabDragHover(win, idx, pos),
                    Message::TabDragEnd(win),
                )
                .dimmed(
                    (is_drag_source && is_active_drag).then_some(iced::Color { a: 0.45, ..mantle }),
                )
                .drop_indicator(drop_indicator);
                if full_label.chars().count() > label_limit && !is_active_drag {
                    styled_tooltip(tile, full_label, TooltipPosition::Bottom, *p)
                } else {
                    tile.into()
                }
            };

            let close = button(
                container(text("×").size(13).color(muted))
                    .height(Fill)
                    .align_y(iced::Center),
            )
            .style(button::text)
            .height(Fill)
            .padding([0, if vertical { 8 } else { 10 }])
            .on_press(Message::CloseTab(win, tab.id));
            let background = move |_: &Theme| container::Style {
                background: Some(tab_bg.into()),
                ..Default::default()
            };
            if vertical {
                let left_strip = container(space::vertical())
                    .width(Length::Fixed(2.0))
                    .height(Fill)
                    .style(move |_| container::Style {
                        background: Some(bar_color.into()),
                        ..Default::default()
                    });

                return container(row![left_strip, center_el, close].align_y(iced::Center))
                    .width(Fill)
                    .height(Length::Fixed(36.0))
                    .style(background)
                    .into();
            }

            let tab_width = (display_chars as f32 * 8.0 + chrome_width).clamp(116.0, max_width);
            let bottom_bar_color = if active { bg_active } else { border };
            let top_accent = container(space::horizontal())
                .width(Fill)
                .height(Length::Fixed(2.0))
                .style(move |_| container::Style {
                    background: Some(bar_color.into()),
                    ..Default::default()
                });

            let bottom_seam = container(space::horizontal())
                .width(Fill)
                .height(Length::Fixed(1.0))
                .style(move |_| container::Style {
                    background: Some(bottom_bar_color.into()),
                    ..Default::default()
                });

            let tab_body = row![center_el, close]
                .width(Fill)
                .height(Fill)
                .align_y(iced::Center);
            container(column![top_accent, tab_body, bottom_seam].height(Fill))
                .width(Length::Fixed(tab_width))
                .height(Fill)
                .style(background)
                .into()
        })
    }

    fn view_vertical_tab_bar<'a>(
        &'a self,
        win: WindowId,
        state: &'a vet_core::WindowState,
        ui: Option<&'a WindowUi>,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let mantle = to_iced(p.mantle());
        let border = to_iced(p.border());
        let muted = to_iced(p.muted());
        let separator = || {
            container(space::horizontal())
                .width(Fill)
                .height(Length::Fixed(1.0))
                .style(move |_| container::Style {
                    background: Some(border.into()),
                    ..Default::default()
                })
        };
        let mut col = column![].spacing(0);
        for cell in self.view_tab_cells(win, state, ui, 0..state.tabs.len(), 200.0) {
            col = col.push(cell).push(separator());
        }

        let new_tab_btn = button(
            container(text("+  New Tab").size(12).color(muted))
                .width(Fill)
                .height(Fill)
                .padding([0, 12])
                .center_y(34),
        )
        .width(Fill)
        .height(Length::Fixed(34.0))
        .padding(0)
        .style(tab_bar_btn(*p))
        .on_press(Message::NewTab(win));

        let body_col = column![
            iced::widget::scrollable(col).height(Fill),
            separator(),
            new_tab_btn,
        ]
        .width(Fill)
        .height(Fill);

        let edge_sep = container(space::vertical())
            .width(Length::Fixed(1.0))
            .height(Fill)
            .style(move |_| container::Style {
                background: Some(border.into()),
                ..Default::default()
            });

        let bar_row = match self.settings_store.current().tab_bar_position {
            TabBarPosition::Right => row![edge_sep, body_col].height(Fill),
            _ => row![body_col, edge_sep].height(Fill),
        };

        mouse_area(
            container(bar_row)
                .width(Length::Fixed(200.0))
                .height(Fill)
                .style(move |_| container::Style {
                    background: Some(mantle.into()),
                    ..Default::default()
                }),
        )
        .on_right_press(Message::OpenContextMenuAtCursor(
            win,
            ContextMenuKind::TabBar { tab: None },
        ))
        .into()
    }

    fn view_tab_bar<'a>(
        &'a self,
        win: WindowId,
        state: &'a vet_core::WindowState,
        ui: Option<&'a WindowUi>,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let mantle = to_iced(p.mantle());
        let border = to_iced(p.border());
        let muted = to_iced(p.muted());
        let v_sep = || {
            container(space::vertical())
                .width(Length::Fixed(1.0))
                .height(Fill)
                .style(move |_| container::Style {
                    background: Some(border.into()),
                    ..Default::default()
                })
        };

        let mut tabs_row = row![].spacing(0).height(Fill).align_y(iced::Center);
        let width = ui.map_or(1000.0, |u| u.window_size.width);
        let active = state
            .tabs
            .iter()
            .position(|t| Some(t.id) == state.active_tab)
            .unwrap_or(0);
        let (visible, max_width) = visible_tabs(width, state.tabs.len(), active);
        for cell in self.view_tab_cells(win, state, ui, visible.clone(), max_width) {
            tabs_row = tabs_row.push(row![cell, v_sep()].height(Fill));
        }

        let filler = mouse_area(
            container(
                column![
                    space::vertical().height(Fill),
                    container(space::horizontal())
                        .width(Fill)
                        .height(Length::Fixed(1.0))
                        .style(move |_| container::Style {
                            background: Some(border.into()),
                            ..Default::default()
                        }),
                ]
                .height(Fill),
            )
            .width(Fill)
            .height(Fill),
        )
        .on_right_press(Message::OpenContextMenuAtCursor(
            win,
            ContextMenuKind::TabBar { tab: None },
        ));

        let tool = |label: &'static str, tip: &'static str, action: Option<Message>| {
            styled_tooltip(
                button(
                    container(text(label).size(18).color(if action.is_some() {
                        muted
                    } else {
                        border
                    }))
                    .center(Fill),
                )
                .width(32)
                .height(Fill)
                .padding(0)
                .style(tab_bar_btn(*p))
                .on_press_maybe(action),
                tip,
                TooltipPosition::Bottom,
                *p,
            )
        };
        let mut strip = row![tabs_row, filler, v_sep()]
            .height(Fill)
            .align_y(iced::Center);
        if visible.len() < state.tabs.len() {
            let previous = visible
                .start
                .checked_sub(1)
                .map(|i| Message::SelectTab(win, state.tabs[i].id));
            let next = state
                .tabs
                .get(visible.end)
                .map(|tab| Message::SelectTab(win, tab.id));
            strip = strip
                .push(tool("‹", "Show previous tabs", previous))
                .push(tool("›", "Show next tabs", next))
                .push(v_sep());
        }
        let picker = styled_tooltip(
            button(
                container(
                    text(format!("Tabs  {}", state.tabs.len()))
                        .size(12)
                        .color(muted),
                )
                .center(Fill),
            )
            .width(64)
            .height(Fill)
            .padding(0)
            .style(tab_bar_btn(*p))
            .on_press(Message::TogglePalette(win, PaletteMode::Tabs)),
            self.keymap
                .shortcut_for("command-palette:tabs")
                .map_or_else(
                    || "Find an open tab or pane".to_owned(),
                    |keys| format!("Find an open tab or pane ({keys})"),
                ),
            TooltipPosition::Bottom,
            *p,
        );
        container(
            strip
                .push(tool(
                    "+",
                    "New tab (Ctrl+Shift+T)",
                    Some(Message::NewTab(win)),
                ))
                .push(v_sep())
                .push(picker),
        )
        .width(Fill)
        .height(Length::Fixed(36.0))
        .style(move |_| container::Style {
            background: Some(mantle.into()),
            ..Default::default()
        })
        .into()
    }

    #[allow(clippy::too_many_arguments)]
    fn view_split_node<'a>(
        &'a self,
        win: WindowId,
        tab: &'a TabState,
        node: &'a SplitNode,
        path: Vec<usize>,
        parent_fraction: f32,
        os_focused: bool,
        show_pane_headers: bool,
    ) -> Element<'a, Message> {
        match node {
            SplitNode::Leaf(pane) => {
                let is_focused = os_focused && tab.focused == pane.id;
                self.view_pane(
                    win,
                    tab,
                    *pane,
                    is_focused,
                    show_pane_headers,
                    tab.pane_count() > 1,
                )
            }
            SplitNode::Branch {
                direction,
                children,
                sizes,
            } => match direction {
                SplitDirection::Horizontal => {
                    let mut r = row![].width(Fill).height(Fill);
                    for (idx, (child, &size)) in children.iter().zip(sizes.iter()).enumerate() {
                        if idx > 0 {
                            r = r.push(Element::new(SplitDivider {
                                window: win,
                                tab: tab.id,
                                direction: SplitDirection::Horizontal,
                                path: path.clone(),
                                divider_index: idx - 1,
                                parent_fraction,
                                palette: self.palette,
                            }));
                        }
                        let mut child_path = path.clone();
                        child_path.push(idx);
                        let portion = (size * 1000.0).round().max(1.0) as u16;
                        let child_el = self.view_split_node(
                            win,
                            tab,
                            child,
                            child_path,
                            parent_fraction * size,
                            os_focused,
                            show_pane_headers,
                        );
                        r = r.push(
                            container(child_el)
                                .width(Length::FillPortion(portion))
                                .height(Fill),
                        );
                    }
                    r.into()
                }
                SplitDirection::Vertical => {
                    let mut c = column![].width(Fill).height(Fill);
                    for (idx, (child, &size)) in children.iter().zip(sizes.iter()).enumerate() {
                        if idx > 0 {
                            c = c.push(Element::new(SplitDivider {
                                window: win,
                                tab: tab.id,
                                direction: SplitDirection::Vertical,
                                path: path.clone(),
                                divider_index: idx - 1,
                                parent_fraction,
                                palette: self.palette,
                            }));
                        }
                        let mut child_path = path.clone();
                        child_path.push(idx);
                        let portion = (size * 1000.0).round().max(1.0) as u16;
                        let child_el = self.view_split_node(
                            win,
                            tab,
                            child,
                            child_path,
                            parent_fraction * size,
                            os_focused,
                            show_pane_headers,
                        );
                        c = c.push(
                            container(child_el)
                                .width(Fill)
                                .height(Length::FillPortion(portion)),
                        );
                    }
                    c.into()
                }
            },
        }
    }

    fn view_pane<'a>(
        &'a self,
        win: WindowId,
        tab: &'a TabState,
        pane: vet_core::Pane,
        is_focused: bool,
        show_header: bool,
        can_extract: bool,
    ) -> Element<'a, Message> {
        let p = self.palette;
        let mantle = to_iced(p.mantle());
        let border = to_iced(p.border());
        let accent = to_iced(p.accent);
        let fg = to_iced(p.foreground);
        let muted = to_iced(p.muted());
        let focus_bar_color = if is_focused {
            accent
        } else {
            iced::Color::TRANSPARENT
        };
        let settings = self.settings_store.current();
        match pane.kind {
            PaneKind::Terminal(sid) => {
                let Some(term) = self.terminals.get(&sid) else {
                    return container(text("Missing terminal")).center(Fill).into();
                };
                let modifiers = self
                    .windows_ui
                    .get(&win)
                    .map(|u| u.modifiers)
                    .unwrap_or(Modifiers::empty());
                let broadcasting = self.is_tab_broadcasting(win);
                let body: Element<'_, Message> = Element::new(Surface {
                    window: win,
                    pane: pane.id,
                    session_id: sid,
                    terminal: term,
                    focused: is_focused,
                    font_size: self.font_size,
                    palette: p,
                    opacity: settings.opacity,
                    cursor_style: settings.cursor_style,
                    cursor_visible: self.cursor_visible || !settings.cursor_blink,
                    broadcasting,
                    modifiers,
                    cwd: Self::live_terminal_cwd(term),
                });
                if !show_header {
                    return body;
                }
                let name = Path::new(&term.launch.program)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let raw_title = if term.screen.title.is_empty() {
                    name
                } else {
                    term.screen.title.clone()
                };
                let display_title = truncate_tab_label(&raw_title, 24);
                let mut actions = row![
                    styled_tooltip(
                        button(text("◫").size(11))
                            .style(ghost_btn(p))
                            .padding([2, 5])
                            .on_press(Message::SplitPane {
                                window: win,
                                target: pane.id,
                                direction: SplitDirection::Horizontal,
                            }),
                        "Split Right (Ctrl+Shift+H)",
                        TooltipPosition::Bottom,
                        p,
                    ),
                    styled_tooltip(
                        button(text("⬓").size(11))
                            .style(ghost_btn(p))
                            .padding([2, 5])
                            .on_press(Message::SplitPane {
                                window: win,
                                target: pane.id,
                                direction: SplitDirection::Vertical,
                            }),
                        "Split Down (Ctrl+Shift+K)",
                        TooltipPosition::Bottom,
                        p,
                    ),
                ]
                .spacing(2)
                .align_y(iced::Center);
                if can_extract {
                    actions = actions.push(styled_tooltip(
                        button(text("Tab").size(10))
                            .style(ghost_btn(p))
                            .padding([2, 5])
                            .on_press(Message::ExtractPane(win, pane.id)),
                        "Extract Pane to Tab",
                        TooltipPosition::Bottom,
                        p,
                    ));
                }
                actions = actions.push(styled_tooltip(
                    button(text("Detach").size(10))
                        .style(ghost_btn(p))
                        .padding([2, 5])
                        .on_press(Message::Detach {
                            window: win,
                            scope: TransferScope::Pane(pane.id),
                            staged: false,
                        }),
                    "Detach Pane to New Window",
                    TooltipPosition::Bottom,
                    p,
                ));
                if can_extract {
                    actions = actions.push(styled_tooltip(
                        button(text("×").size(12))
                            .style(ghost_btn(p))
                            .padding([1, 5])
                            .on_press(Message::ClosePane(win, pane.id)),
                        "Close Pane",
                        TooltipPosition::Bottom,
                        p,
                    ));
                }
                let top_focus = container(space::horizontal())
                    .width(Fill)
                    .height(Length::Fixed(2.0))
                    .style(move |_| container::Style {
                        background: Some(focus_bar_color.into()),
                        ..Default::default()
                    });
                let bottom_line = container(space::horizontal())
                    .width(Fill)
                    .height(Length::Fixed(1.0))
                    .style(move |_| container::Style {
                        background: Some(border.into()),
                        ..Default::default()
                    });
                let header_bar = container(
                    row![
                        text("●").size(9).color(if term.session.is_some() {
                            to_iced(p.ansi[2])
                        } else {
                            to_iced(p.ansi[3])
                        }),
                        text(display_title)
                            .size(11)
                            .color(if is_focused { fg } else { muted })
                            .wrapping(iced::advanced::text::Wrapping::None),
                        space::horizontal(),
                        actions,
                    ]
                    .spacing(6)
                    .align_y(iced::Center),
                )
                .width(Fill)
                .height(25)
                .padding([0, 8])
                .center_y(25)
                .style(move |_| container::Style {
                    background: Some(mantle.into()),
                    ..Default::default()
                });
                let header = column![top_focus, header_bar, bottom_line].width(Fill);
                column![header, body].width(Fill).height(Fill).into()
            }
            PaneKind::Editor(did) => {
                let Some(ed) = self.editors.get(&did) else {
                    return container(text("Missing editor")).center(Fill).into();
                };
                let dirty = ed.doc.is_dirty();
                let (line, col) = ed.doc.cursor_line_col_1based();
                let display_title = truncate_tab_label(&ed.display_title(), 22);
                let save_btn = button(text("Save").size(10))
                    .padding([2, 6])
                    .on_press(Message::SaveDocument(win, did));
                let save_el: Element<'_, Message> = if dirty {
                    styled_tooltip(
                        save_btn.style(accent_pill_btn(p)),
                        "Save File (Ctrl+S)",
                        TooltipPosition::Bottom,
                        p,
                    )
                } else {
                    styled_tooltip(
                        save_btn.style(ghost_btn(p)),
                        "Save File (Ctrl+S)",
                        TooltipPosition::Bottom,
                        p,
                    )
                };
                let mut actions = row![save_el].spacing(2).align_y(iced::Center);
                if can_extract {
                    actions = actions.push(styled_tooltip(
                        button(text("Tab").size(10))
                            .style(ghost_btn(p))
                            .padding([2, 5])
                            .on_press(Message::ExtractPane(win, pane.id)),
                        "Extract Editor to Tab",
                        TooltipPosition::Bottom,
                        p,
                    ));
                }
                actions = actions
                    .push(styled_tooltip(
                        button(text("Detach").size(10))
                            .style(ghost_btn(p))
                            .padding([2, 5])
                            .on_press(Message::Detach {
                                window: win,
                                scope: TransferScope::Pane(pane.id),
                                staged: false,
                            }),
                        "Detach Editor to New Window",
                        TooltipPosition::Bottom,
                        p,
                    ))
                    .push(styled_tooltip(
                        button(text("×").size(12))
                            .style(ghost_btn(p))
                            .padding([1, 5])
                            .on_press(Message::ClosePane(win, pane.id)),
                        "Close Pane",
                        TooltipPosition::Bottom,
                        p,
                    ));
                let _ = tab;
                let top_focus = container(space::horizontal())
                    .width(Fill)
                    .height(Length::Fixed(2.0))
                    .style(move |_| container::Style {
                        background: Some(focus_bar_color.into()),
                        ..Default::default()
                    });
                let bottom_line = container(space::horizontal())
                    .width(Fill)
                    .height(Length::Fixed(1.0))
                    .style(move |_| container::Style {
                        background: Some(border.into()),
                        ..Default::default()
                    });
                let header_bar = container(
                    row![
                        text(if dirty { "●" } else { "○" }).size(9).color(if dirty {
                            to_iced(p.ansi[3])
                        } else {
                            to_iced(p.ansi[2])
                        }),
                        text(display_title)
                            .size(11)
                            .color(if is_focused { fg } else { muted })
                            .wrapping(iced::advanced::text::Wrapping::None),
                        text(ed.doc.language().label())
                            .size(10)
                            .color(muted)
                            .wrapping(iced::advanced::text::Wrapping::None),
                        text(format!("Ln {line}:{col}"))
                            .size(10)
                            .color(muted)
                            .wrapping(iced::advanced::text::Wrapping::None),
                        space::horizontal(),
                        actions,
                    ]
                    .spacing(6)
                    .align_y(iced::Center),
                )
                .width(Fill)
                .height(25)
                .padding([0, 8])
                .center_y(25)
                .style(move |_| container::Style {
                    background: Some(mantle.into()),
                    ..Default::default()
                });
                let header = column![top_focus, header_bar, bottom_line].width(Fill);
                let body: Element<'_, Message> = Element::new(EditorSurface {
                    window: win,
                    pane: pane.id,
                    doc_id: did,
                    editor: ed,
                    focused: is_focused,
                    word_wrap: settings.editor_word_wrap,
                    font_size: self.font_size,
                    palette: p,
                });
                column![header, body].width(Fill).height(Fill).into()
            }
        }
    }

    fn view_bottom_bar<'a>(
        &'a self,
        win: WindowId,
        state: &'a vet_core::WindowState,
        ui: Option<&'a WindowUi>,
    ) -> Element<'a, Message> {
        let p = self.palette;
        let mantle = to_iced(p.mantle());
        let border = to_iced(p.border());
        let top_seam = container(space::horizontal())
            .width(Fill)
            .height(Length::Fixed(1.0))
            .style(move |_| container::Style {
                background: Some(border.into()),
                ..Default::default()
            });
        if ui.is_some_and(|u| u.dirty_close) {
            let warn_bg = to_iced(p.surface());
            let bar = container(
                row![
                    pill_badge("Unsaved changes", p.ansi[3]),
                    text("Save or discard edits before closing this window")
                        .size(12)
                        .color(to_iced(p.foreground)),
                    space::horizontal(),
                    button(text("Save & Close (S)").size(11))
                        .style(primary_btn(p))
                        .padding([3, 10])
                        .on_press(Message::ConfirmSaveAndClose(win)),
                    button(text("Discard (D)").size(11))
                        .style(danger_btn(p))
                        .padding([3, 10])
                        .on_press(Message::ConfirmDiscardClose(win)),
                    button(text("Cancel (Esc)").size(11))
                        .style(ghost_btn(p))
                        .padding([3, 8])
                        .on_press(Message::CancelDirtyClose(win)),
                ]
                .spacing(8)
                .align_y(iced::Center),
            )
            .width(Fill)
            .height(33)
            .padding([0, 12])
            .center_y(33)
            .style(move |_| container::Style {
                background: Some(warn_bg.into()),
                ..Default::default()
            });
            return column![top_seam, bar].width(Fill).into();
        }

        let hibernated = self.hibernated_count(win);
        let width = ui.map_or(1000.0, |u| u.window_size.width);
        let close = || {
            button("×")
                .style(button::text)
                .on_press(Message::CloseBar(win))
        };
        let prompt = |label: iced::widget::Text<'a>,
                      value: String,
                      hint: iced::widget::Text<'a>,
                      error: Option<&'a str>| {
            let info = match error {
                Some(err) => text(err).color(to_iced(p.ansi[1])),
                None => hint.color(to_iced(p.muted())),
            };
            row![
                label.size(13),
                text(value).font(Font::MONOSPACE).size(14),
                space::horizontal(),
                info.size(12),
                close(),
            ]
        };
        let title = |label: &'static str| text(label).color(to_iced(p.accent));
        let status = match ui.map(|u| &u.bar) {
            Some(BottomBar::Find { query, error }) => row![
                title(
                    if matches!(
                        state.focused_pane().map(|p| p.kind),
                        Some(PaneKind::Editor(_))
                    ) {
                        "Find"
                    } else {
                        "Find regex"
                    }
                )
                .size(13),
                text(prompt_tail(
                    query,
                    (((width - 280.0) / 9.0) as usize).clamp(8, 36)
                ))
                .font(Font::MONOSPACE)
                .size(14),
                space::horizontal(),
                text(error.as_deref().unwrap_or(if width >= 940.0 {
                    "Enter next  ·  Shift+Enter previous  ·  Esc close"
                } else {
                    ""
                }))
                .size(12)
                .color(if error.is_some() {
                    to_iced(p.ansi[1])
                } else {
                    to_iced(p.muted())
                }),
                button("↑")
                    .style(button::text)
                    .on_press(Message::NextMatch(win, true)),
                button("↓")
                    .style(button::text)
                    .on_press(Message::NextMatch(win, false)),
                close(),
            ],
            Some(BottomBar::OpenFile { input, error }) => prompt(
                text("Open file").color(to_iced(p.ansi[4])),
                prompt_tail(input, 48),
                text("Enter path relative to cwd"),
                error.as_deref(),
            ),
            Some(BottomBar::SaveWorkspace { input, error }) => prompt(
                title("Save workspace as"),
                prompt_tail(input, 40),
                text("Enter unique name and press Enter"),
                error.as_deref(),
            ),
            Some(BottomBar::AddProfile { input, error }) => prompt(
                title("New profile"),
                prompt_tail(input, 44),
                text("Format: name | program [args]"),
                error.as_deref(),
            ),
            Some(BottomBar::AddSnippet { input, error }) => prompt(
                title("New snippet"),
                prompt_tail(input, 44),
                text("Format: name :: command (\\n for newline)"),
                error.as_deref(),
            ),
            Some(BottomBar::SearchHistory { query }) => prompt(
                title("History FTS5"),
                prompt_tail(query, 40),
                text(format!("{} matches", self.history_sessions.len())),
                None,
            ),
            Some(BottomBar::WorkspaceSearch { query }) => prompt(
                title("Search Workspace"),
                prompt_tail(query, 44),
                text("Press Enter to search"),
                None,
            ),
            Some(BottomBar::GitCommit { message, error }) => prompt(
                title("Git Commit"),
                prompt_tail(message, 44),
                text("Enter commit message and press Enter"),
                error.as_deref(),
            ),
            Some(BottomBar::Replace { input, error }) => prompt(
                title("Replace"),
                prompt_tail(input, 44),
                text("find => replace (↵ next · Shift+↵ all)"),
                error.as_deref(),
            ),
            Some(BottomBar::AddSshHost {
                edit_id,
                input,
                error,
            }) => prompt(
                title(if edit_id.is_some() {
                    "Edit SSH host"
                } else {
                    "Add SSH host"
                }),
                prompt_tail(input, 48),
                text("Name | user@host[:port] | key[:path] / agent / password"),
                error.as_deref(),
            ),
            Some(BottomBar::SshSecretPrompt {
                host_label,
                kind,
                save_to_keyring,
                input,
                error,
                ..
            }) => {
                let masked = "•".repeat(input.chars().count().min(32));
                let mode = if *save_to_keyring {
                    "Keyring (Tab: one-shot)"
                } else {
                    "One-shot (Tab: keyring)"
                };
                prompt(
                    text(format!("{} for {}", kind.as_str(), host_label)).color(to_iced(p.accent)),
                    format!("{masked}│"),
                    text(mode),
                    error.as_deref(),
                )
            }
            Some(BottomBar::SftpUpload { input, error }) => prompt(
                title("SFTP upload"),
                prompt_tail(input, 48),
                text("Local file path · ↵ upload"),
                error.as_deref(),
            ),
            Some(BottomBar::GoToLine { input, error }) => prompt(
                title("Go to Line"),
                prompt_tail(input, 24),
                text("line or line:col · ↵ jump"),
                error.as_deref(),
            ),
            Some(BottomBar::GitCreateBranch { input, error }) => prompt(
                title("New Git Branch"),
                prompt_tail(input, 36),
                text("Branch name · ↵ create & checkout"),
                error.as_deref(),
            ),
            Some(BottomBar::GitStashPush { input, error }) => prompt(
                title("Git Stash"),
                prompt_tail(input, 44),
                text("Optional message · ↵ stash changes"),
                error.as_deref(),
            ),
            Some(BottomBar::AddSshTunnel {
                host_name,
                input,
                error,
                ..
            }) => prompt(
                text(format!("Tunnel ({host_name})")).color(to_iced(p.accent)),
                prompt_tail(input, 44),
                text("L 5432:127.0.0.1:5432 · R 8080:127.0.0.1:3000 · D 1080"),
                error.as_deref(),
            ),
            _ => match state.focused_pane().map(|p| p.kind) {
                Some(PaneKind::Editor(did)) => {
                    if let Some(ed) = self.editors.get(&did) {
                        let dirty = ed.doc.is_dirty();
                        let (line, col) = ed.doc.cursor_line_col_1based();
                        let label = ed
                            .notice
                            .clone()
                            .or_else(|| ui.and_then(|u| u.notice.clone()))
                            .unwrap_or_else(|| ed.doc.title());
                        let comp_hint = ed
                            .doc
                            .completion_suffix()
                            .map(|s| format!("Tab → {s}"))
                            .unwrap_or_default();
                        let cursor_seg = if ed.doc.has_extra_cursors() {
                            format!(" · {} cursors", ed.doc.all_selections().len())
                        } else {
                            String::new()
                        };
                        let wrap_seg = if self.settings_store.current().editor_word_wrap {
                            " · Wrap"
                        } else {
                            ""
                        };
                        let eol_label = ed.doc.line_ending().label();
                        let status_meta = format!(
                            "{}{cursor_seg}{wrap_seg} · {eol_label} · Ln {line}, Col {col}",
                            ed.doc.language().label(),
                        );
                        row![
                            text("●").size(11).color(if dirty {
                                to_iced(p.ansi[3])
                            } else {
                                to_iced(p.ansi[2])
                            }),
                            text(label)
                                .size(13)
                                .wrapping(iced::advanced::text::Wrapping::None),
                            text(comp_hint)
                                .font(Font::MONOSPACE)
                                .size(11)
                                .color(to_iced(p.accent)),
                            space::horizontal(),
                            text(if hibernated > 0 {
                                format!("☾ {hibernated}")
                            } else {
                                String::new()
                            })
                            .size(12)
                            .color(to_iced(p.muted())),
                            text(status_meta).size(11).color(to_iced(p.muted())),
                            button(text("Detach All").size(11))
                                .style(ghost_btn(p))
                                .padding([2, 7])
                                .on_press(Message::Detach {
                                    window: win,
                                    scope: TransferScope::AllPanes,
                                    staged: false,
                                }),
                            button(text("Save  Ctrl S").size(11))
                                .style(toggle_pill_btn(p, dirty))
                                .padding([2, 8])
                                .on_press(Message::SaveDocument(win, did)),
                        ]
                    } else {
                        row![text("Editor").size(12)]
                    }
                }
                Some(PaneKind::Terminal(sid)) => {
                    if let Some(term) = self.terminals.get(&sid) {
                        let s = term.screen.size;
                        let name = Path::new(&term.launch.program)
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy();
                        let offset = term.screen.term.grid().display_offset();
                        let label = term
                            .notice
                            .clone()
                            .or_else(|| ui.and_then(|u| u.notice.clone()))
                            .unwrap_or_else(|| name.into_owned());
                        let git_branch = ui
                            .and_then(|u| u.git.status.as_ref())
                            .map(|st| st.branch.clone())
                            .filter(|b| !b.is_empty());
                        let theme_name = self.settings_store.current().theme.clone();
                        let action: Element<'_, Message> = if term.started && term.session.is_none()
                        {
                            button(text("Restart  ↵").size(11))
                                .style(accent_pill_btn(p))
                                .padding([2, 8])
                                .on_press(Message::RestartTerminal(win, sid))
                                .into()
                        } else {
                            button(text("Find  Ctrl F").size(11))
                                .style(ghost_btn(p))
                                .padding([2, 7])
                                .on_press(Message::Find(win))
                                .into()
                        };
                        let mut status_row = row![
                            text("●").size(10).color(if term.session.is_some() {
                                to_iced(p.ansi[2])
                            } else {
                                to_iced(p.ansi[3])
                            }),
                            text(label)
                                .size(12)
                                .color(to_iced(p.foreground))
                                .wrapping(iced::advanced::text::Wrapping::None),
                        ];
                        if let Some(branch) = git_branch {
                            status_row = status_row.push(
                                button(
                                    text(format!("⎇ {branch}"))
                                        .size(11)
                                        .color(to_iced(p.accent))
                                        .wrapping(iced::advanced::text::Wrapping::None),
                                )
                                .style(ghost_btn(p))
                                .padding([2, 6])
                                .on_press(Message::SelectSidebarPanel(win, "git".to_owned())),
                            );
                        }
                        status_row = status_row.push(space::horizontal());
                        if self.is_tab_broadcasting(win) {
                            status_row = status_row.push(
                                button(text("BROADCAST ON").size(10))
                                    .style(danger_btn(p))
                                    .padding([2, 7])
                                    .on_press(Message::ToggleBroadcastInput(win)),
                            );
                        }
                        if hibernated > 0 {
                            status_row = status_row
                                .push(pill_badge(format!("☾ {hibernated} paused"), p.muted()));
                        }
                        if offset > 0 {
                            status_row =
                                status_row.push(pill_badge(format!("↑ {offset}"), p.accent));
                        }
                        status_row
                            .push(
                                button(
                                    text(theme_name)
                                        .size(11)
                                        .color(to_iced(p.muted()))
                                        .wrapping(iced::advanced::text::Wrapping::None),
                                )
                                .style(ghost_btn(p))
                                .padding([2, 6])
                                .on_press(Message::ToggleSettings(win)),
                            )
                            .push(
                                text(format!("{} × {}", s.cols, s.rows))
                                    .font(Font::MONOSPACE)
                                    .size(11)
                                    .color(to_iced(p.muted())),
                            )
                            .push(action)
                    } else {
                        row![text("Terminal").size(12)]
                    }
                }
                None => row![text(WINDOW_TITLE).size(12)],
            },
        };

        let bar = container(status.spacing(8).align_y(iced::Center))
            .width(Fill)
            .height(33)
            .padding([0, 12])
            .center_y(33)
            .style(move |_| container::Style {
                background: Some(mantle.into()),
                ..Default::default()
            });
        column![top_seam, bar].width(Fill).into()
    }
}

fn prompt_tail(input: &str, limit: usize) -> String {
    let start = input
        .char_indices()
        .rev()
        .nth(limit)
        .map_or(0, |(i, c)| i + c.len_utf8());
    format!("{}│", &input[start..])
}

fn parse_profile_prompt(raw: &str) -> Result<ShellProfile, String> {
    let (name_raw, cmd_raw) = raw
        .split_once('|')
        .ok_or_else(|| "Use format: name | program [args]".to_owned())?;
    let name = name_raw.trim();
    let mut parts = cmd_raw.split_whitespace();
    let program = parts
        .next()
        .ok_or_else(|| "Specify a program after '|'".to_owned())?
        .to_owned();
    let args: Vec<String> = parts.map(str::to_owned).collect();
    Ok(ShellProfile {
        id: String::new(),
        name: name.to_owned(),
        program,
        args,
        cwd: None,
        env: BTreeMap::new(),
    })
}

fn parse_snippet_prompt(raw: &str) -> Result<(String, String), String> {
    let (name_raw, body_raw) = raw
        .split_once("::")
        .ok_or_else(|| "Use format: name :: command".to_owned())?;
    let content = body_raw.trim_start().replace("\\n", "\n");
    Ok((name_raw.trim().to_owned(), content))
}

fn format_ssh_host_prompt(host: &SshHost) -> String {
    let target = host.display_target();
    let auth = match host.auth_type {
        SshAuthType::Key => match &host.private_key_path {
            Some(k) if !k.is_empty() => format!("key:{k}"),
            _ => "key".to_owned(),
        },
        SshAuthType::Agent => "agent".to_owned(),
        SshAuthType::Password => "password".to_owned(),
    };
    format!("{} | {} | {}", host.name, target, auth)
}

fn parse_ssh_host_prompt(raw: &str, existing: Option<&SshHost>) -> Result<SshHost, String> {
    let parts: Vec<&str> = raw.split('|').map(str::trim).collect();
    if parts.len() < 2 {
        return Err("Use 'Name | user@host[:port] | key[:path] / agent / password'".to_owned());
    }
    let name = parts[0].to_owned();
    let target = parts[1];
    let Some((user, host_port)) = target.rsplit_once('@') else {
        return Err("Target must be 'user@host' or 'user@host:port'".to_owned());
    };
    let (host, port) = if let Some((h, p)) = host_port.rsplit_once(':') {
        if let Ok(port_num) = p.parse::<u16>() {
            (h.to_owned(), port_num)
        } else {
            return Err(format!("Invalid SSH port '{p}'"));
        }
    } else {
        (host_port.to_owned(), 22)
    };
    let auth_raw = parts.get(2).copied().unwrap_or("key");
    let (auth_type, private_key_path) = if let Some(path) = auth_raw.strip_prefix("key:") {
        (SshAuthType::Key, Some(path.trim().to_owned()))
    } else if auth_raw.eq_ignore_ascii_case("key") {
        (SshAuthType::Key, None)
    } else if auth_raw.eq_ignore_ascii_case("agent") {
        (SshAuthType::Agent, None)
    } else if auth_raw.eq_ignore_ascii_case("password") {
        (SshAuthType::Password, None)
    } else {
        return Err("Auth must be 'key', 'key:/path/to/key', 'agent', or 'password'".to_owned());
    };
    let id = existing.map(|e| e.id.clone()).unwrap_or_else(|| {
        format!(
            "ssh-{}-{}",
            now_epoch_ms(),
            name.chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .take(12)
                .collect::<String>()
        )
    });
    let host_entry = SshHost {
        id,
        name,
        host,
        port,
        username: user.to_owned(),
        auth_type,
        private_key_path,
        has_keyring_secret: existing.is_some_and(|e| e.has_keyring_secret),
        tunnels: existing.map(|e| e.tunnels.clone()).unwrap_or_default(),
    };
    vet_remote::validate_ssh_host(&host_entry)?;
    Ok(host_entry)
}

fn send_os_notification(title: &str, body: &str) {
    #[cfg(all(target_os = "linux", not(test)))]
    {
        let _ = std::process::Command::new("notify-send")
            .arg("--app-name=Vet")
            .arg("--")
            .arg(title)
            .arg(body)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
    #[cfg(not(all(target_os = "linux", not(test))))]
    {
        let _ = (title, body);
    }
}

fn install_native_e_helper(state_dir: &Path) -> Option<PathBuf> {
    let bin_dir = state_dir.join("bin");
    fs::create_dir_all(&bin_dir).ok()?;
    let helper = bin_dir.join("e");
    let script = "#!/bin/sh\nif [ \"$#\" -lt 1 ]; then\n  printf 'usage: e <file[:line[:col]]>\\n' >&2\n  exit 1\nfi\nprintf '\\033]999;edit;%s\\007' \"$1\"\n";
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o700);
    }
    let mut f = opts.open(&helper).ok()?;
    std::io::Write::write_all(&mut f, script.as_bytes()).ok()?;

    #[cfg(windows)]
    {
        let cmd_helper = bin_dir.join("e.cmd");
        // Set VET_E_ARG cleanly so special characters in paths never get interpreted by PowerShell.
        let safe_cmd_script = concat!(
            "@echo off\r\n",
            "if \"%~1\"==\"\" (\r\n",
            "  echo usage: e ^<file[:line[:col]]^> 1>&2\r\n",
            "  exit /b 1\r\n",
            ")\r\n",
            "set \"VET_E_ARG=%~1\"\r\n",
            "powershell -NoProfile -NonInteractive -Command \"[Console]::Out.Write(([char]27) + ']999;edit;' + $env:VET_E_ARG + ([char]7))\"\r\n"
        );
        let _ = fs::write(&cmd_helper, safe_cmd_script.as_bytes());
    }

    Some(bin_dir)
}

fn prepend_launch_path(launch: &mut Launch, bin_dir: &Path) {
    let existing = launch
        .env
        .iter()
        .find(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case("PATH"))
        .map(|(_, v)| v.clone())
        .or_else(|| std::env::var_os("PATH"))
        .unwrap_or_default();
    let mut entries = vec![bin_dir.to_path_buf()];
    if !existing.is_empty() {
        entries.extend(std::env::split_paths(&existing));
    }
    let combined = std::env::join_paths(&entries).unwrap_or_else(|_| {
        let mut fallback = bin_dir.as_os_str().to_os_string();
        if !existing.is_empty() {
            #[cfg(windows)]
            fallback.push(";");
            #[cfg(not(windows))]
            fallback.push(":");
            fallback.push(existing);
        }
        fallback
    });
    if let Some((_, slot)) = launch
        .env
        .iter_mut()
        .find(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case("PATH"))
    {
        *slot = combined;
    } else {
        launch.env.push(("PATH".into(), combined));
    }
}

fn format_git_diff_text(diff: &vet_workspace::GitDiff) -> String {
    let scope = if diff.untracked {
        "Untracked"
    } else if diff.staged {
        "Staged Diff"
    } else {
        "Working Tree Diff"
    };
    let mut out = format!(
        "# {scope}: {} (+{} -{})\n\n",
        diff.path, diff.added, diff.removed
    );
    if diff.lines.is_empty() {
        out.push_str("(no diff output for this scope)\n");
    } else {
        for line in &diff.lines {
            out.push_str(&line.text);
            out.push('\n');
        }
        if diff.truncated {
            out.push_str("\n… diff output truncated …\n");
        }
    }
    out
}

/// Keep the active tab and the toolbar on screen without shifting tabs on each click.
fn visible_tabs(width: f32, count: usize, active: usize) -> (std::ops::Range<usize>, f32) {
    let available = width - 98.0; // New tab, tab picker and separators.
    let overflow = count as f32 * 117.0 > available;
    let room = if overflow {
        available - 65.0
    } else {
        available
    };
    let capacity = ((room / 117.0).floor() as usize).max(1).min(count.max(1));
    // Balance the groups so the last page isn't a lone tab on an empty strip.
    let pages = count.max(1).div_ceil(capacity);
    let capacity = count.max(1).div_ceil(pages);
    let start = active.min(count.saturating_sub(1)) / capacity * capacity;
    let width = (room / capacity as f32 - 1.0).floor().clamp(116.0, 232.0);
    (start..(start + capacity).min(count), width)
}

fn truncate_tab_label(raw: &str, max_chars: usize) -> String {
    if raw.chars().count() <= max_chars {
        return raw.to_owned();
    }
    let mut out: String = raw.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn spawn_external_url(url: String) {
    // Only validated `http://` or `https://` URLs reach here, so passing `url` as a
    // single argument without `--` is safe against option injection and compatible with
    // `xdg-open` (which rejects `--` as an unexpected option).
    std::thread::spawn(move || {
        #[cfg(target_os = "macos")]
        let mut cmd = std::process::Command::new("open");
        #[cfg(target_os = "windows")]
        let mut cmd = {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let mut c = std::process::Command::new("cmd");
            c.creation_flags(CREATE_NO_WINDOW);
            c.args(["/C", "start", ""]);
            c
        };
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let mut cmd = std::process::Command::new("xdg-open");

        let _ = cmd
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    });
}

fn schedule_blink_tick() -> Task<Message> {
    Task::perform(
        async move {
            let (tx, rx) = async_channel::bounded(1);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(530));
                let _ = tx.send_blocking(());
            });
            let _ = rx.recv().await;
        },
        |()| Message::BlinkTick,
    )
}

fn schedule_system_tick() -> Task<Message> {
    Task::perform(
        async move {
            let (tx, rx) = async_channel::bounded(1);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(1));
                let _ = tx.send_blocking(());
            });
            let _ = rx.recv().await;
        },
        |()| Message::SystemMonitorTick,
    )
}

fn is_interactive_local_shell(launch: &Launch, default_program: &OsStr) -> bool {
    let has_non_interactive_flag = launch.args.iter().any(|arg| {
        let s = arg.to_string_lossy();
        matches!(
            s.to_ascii_lowercase().as_str(),
            "-c" | "/c" | "-command" | "-file" | "-encodedcommand"
        )
    });
    if has_non_interactive_flag {
        return false;
    }
    if launch.program == default_program {
        return true;
    }
    let shell = Path::new(&launch.program)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        shell.as_str(),
        "sh" | "bash"
            | "zsh"
            | "fish"
            | "dash"
            | "ash"
            | "ksh"
            | "mksh"
            | "tcsh"
            | "csh"
            | "nu"
            | "nu.exe"
            | "elvish"
            | "ion"
            | "xonsh"
            | "pwsh"
            | "pwsh.exe"
            | "powershell"
            | "powershell.exe"
            | "cmd"
            | "cmd.exe"
    )
}

fn format_cd_command(program: &OsStr, dir: &Path) -> Option<String> {
    let raw = dir.to_str()?;
    if raw.is_empty() || raw.chars().any(|c| c == '\0' || c == '\r' || c == '\n') {
        return None;
    }
    let shell = Path::new(program)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(
        shell.as_str(),
        "pwsh" | "pwsh.exe" | "powershell" | "powershell.exe"
    ) {
        let escaped = raw.replace('\'', "''");
        Some(format!("Set-Location -LiteralPath '{escaped}'\r"))
    } else if matches!(shell.as_str(), "cmd" | "cmd.exe") {
        if raw.contains('"') || raw.contains('%') {
            return None;
        }
        Some(format!("cd /d \"{raw}\"\r"))
    } else if matches!(shell.as_str(), "nu" | "nu.exe") {
        let escaped = raw.replace('\\', "\\\\").replace('"', "\\\"");
        Some(format!("cd \"{escaped}\"\r"))
    } else if shell == "fish" {
        let escaped = raw.replace('\\', "\\\\").replace('\'', "\\'");
        Some(format!("cd -- '{escaped}'\r"))
    } else {
        let escaped = raw.replace('\'', "'\\''");
        Some(format!("cd -- '{escaped}'\r"))
    }
}

/// Zero-size keyboard capture widget used on pending transfer destination windows.
struct KeyTrap {
    window: WindowId,
}

fn iced_key_to_stroke(
    key: &Key<&str>,
    physical_key: Physical,
    modifiers: Modifiers,
) -> Option<KeyStroke> {
    if !modifiers.control() && !modifiers.alt() {
        return None;
    }
    let name = match key {
        Key::Character(s) if !s.is_empty() => s.to_ascii_lowercase(),
        Key::Named(Named::Tab) => "tab".to_owned(),
        Key::Named(Named::PageUp) => "pageup".to_owned(),
        Key::Named(Named::PageDown) => "pagedown".to_owned(),
        Key::Named(Named::ArrowLeft) => "arrowleft".to_owned(),
        Key::Named(Named::ArrowRight) => "arrowright".to_owned(),
        Key::Named(Named::ArrowUp) => "arrowup".to_owned(),
        Key::Named(Named::ArrowDown) => "arrowdown".to_owned(),
        Key::Named(Named::Enter) => "enter".to_owned(),
        Key::Named(Named::Escape) => "escape".to_owned(),
        Key::Named(Named::F1) => "f1".to_owned(),
        Key::Named(Named::F2) => "f2".to_owned(),
        Key::Named(Named::F3) => "f3".to_owned(),
        Key::Named(Named::F4) => "f4".to_owned(),
        Key::Named(Named::F5) => "f5".to_owned(),
        Key::Named(Named::F6) => "f6".to_owned(),
        Key::Named(Named::F7) => "f7".to_owned(),
        Key::Named(Named::F8) => "f8".to_owned(),
        Key::Named(Named::F9) => "f9".to_owned(),
        Key::Named(Named::F10) => "f10".to_owned(),
        Key::Named(Named::F11) => "f11".to_owned(),
        Key::Named(Named::F12) => "f12".to_owned(),
        _ => match physical_key {
            Physical::Code(Code::Tab) => "tab".to_owned(),
            Physical::Code(Code::PageUp) => "pageup".to_owned(),
            Physical::Code(Code::PageDown) => "pagedown".to_owned(),
            Physical::Code(Code::ArrowLeft) => "arrowleft".to_owned(),
            Physical::Code(Code::ArrowRight) => "arrowright".to_owned(),
            Physical::Code(Code::ArrowUp) => "arrowup".to_owned(),
            Physical::Code(Code::ArrowDown) => "arrowdown".to_owned(),
            Physical::Code(Code::Enter) => "enter".to_owned(),
            Physical::Code(Code::Escape) => "escape".to_owned(),
            _ => return None,
        },
    };
    Some(KeyStroke::new(
        modifiers.control(),
        modifiers.shift(),
        modifiers.alt(),
        name,
    ))
}

impl Widget<Message, Theme, Renderer> for KeyTrap {
    fn size(&self) -> IcedSize<Length> {
        IcedSize::new(Length::Shrink, Length::Shrink)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Shrink, Length::Shrink)
    }

    fn update(
        &mut self,
        _: &mut Tree,
        event: &iced::Event,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        if let iced::Event::Keyboard(key) = event {
            shell.publish(Message::Key(self.window, key.clone()));
            shell.capture_event();
        }
    }

    fn draw(
        &self,
        _: &Tree,
        _: &mut Renderer,
        _: &Theme,
        _: &iced::advanced::renderer::Style,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;
    use vet_core::builtin_theme;

    fn key_ev(
        key: Key,
        physical_key: Physical,
        modifiers: Modifiers,
        text: Option<&str>,
    ) -> keyboard::Event {
        keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key,
            location: keyboard::Location::Standard,
            modifiers,
            text: text.map(Into::into),
            repeat: false,
        }
    }

    fn press(key: Named) -> keyboard::Event {
        key_ev(
            Key::Named(key),
            Physical::Unidentified(keyboard::key::NativeCode::Unidentified),
            Modifiers::empty(),
            None,
        )
    }

    fn test_app_with_file() -> (
        App,
        tempfile::TempDir,
        PathBuf,
        WindowId,
        DocumentId,
        SessionId,
    ) {
        let dir = tempdir().unwrap();
        let file = dir.path().join("notes.rs");
        fs::write(&file, "fn main() {}\n").unwrap();
        let mut launch = Launch::local().unwrap();
        launch.cwd = dir.path().to_path_buf();
        let cfg = dir.path().join("config.json5");
        let (app, _) = App::boot(BootConfig {
            launch,
            edit_paths: vec![file.clone()],
            close_on_exit: false,
            max_active_override: Some(8),
            config_path: cfg,
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: true,
        });
        let win = app.workspace.window_ids()[0];
        let panes = app.workspace.window(win).unwrap().all_panes();
        let sid = match panes[0].kind {
            PaneKind::Terminal(s) => s,
            _ => panic!("expected terminal pane"),
        };
        let did = match panes[1].kind {
            PaneKind::Editor(d) => d,
            _ => panic!("expected editor pane"),
        };
        (app, dir, file, win, did, sid)
    }

    #[test]
    fn prompt_edits_filter_controls_and_limit_unicode_by_character() {
        let mut bar = BottomBar::SaveWorkspace {
            input: "ä".repeat(62),
            error: Some("invalid".into()),
        };
        bar.edit(BarEdit::Insert("\r\n🦀\t東京"));
        let BottomBar::SaveWorkspace { input, error } = &bar else {
            unreachable!()
        };
        assert_eq!(input.chars().count(), 64);
        assert_eq!(prompt_tail(input, 2), "🦀東│");
        assert!(error.is_none());
        bar.set_error(Some("invalid".into()));
        bar.edit(BarEdit::Backspace);
        let BottomBar::SaveWorkspace { input, error } = &bar else {
            unreachable!()
        };
        assert_eq!(prompt_tail(input, 2), "ä🦀│");
        assert!(error.is_none());
        assert_eq!(prompt_tail("", 40), "│");
    }

    #[test]
    fn prompt_backspace_updates_live_search_without_editing_the_document() {
        let (mut app, _dir, _, win, did, _) = test_app_with_file();
        let before = app.editors[&did].doc.to_text();
        let _ = app.update(Message::WorkspaceSearchPrompt(win));
        app.insert_text(win, "αβ", true);
        let _ = app.handle_key(win, press(Named::Backspace));
        assert_eq!(app.windows_ui[&win].search.query, "α");
        let _ = app.handle_key(win, press(Named::Escape));
        assert_eq!(app.windows_ui[&win].bar, BottomBar::None);

        let _ = app.update(Message::SearchHistoryPrompt(win));
        app.insert_text(win, "abc", false);
        let _ = app.handle_key(win, press(Named::Backspace));
        assert_eq!(app.history_query, "ab");
        let _ = app.handle_key(win, press(Named::Escape));

        let _ = app.update(Message::Find(win));
        app.insert_text(win, "mainx", false);
        assert!(matches!(
            app.windows_ui[&win].bar,
            BottomBar::Find { error: Some(_), .. }
        ));
        let _ = app.handle_key(win, press(Named::Backspace));
        assert!(matches!(
            app.windows_ui[&win].bar,
            BottomBar::Find { error: None, .. }
        ));
        let _ = app.handle_key(win, press(Named::F3));
        assert_eq!(app.editors[&did].doc.to_text(), before);
    }

    #[test]
    fn dirty_close_blocks_until_resolved_and_cancel_preserves_edits() {
        let (mut app, _dir, _file, win, did, _sid) = test_app_with_file();
        app.editors
            .get_mut(&did)
            .unwrap()
            .doc
            .insert_text("// dirty\n");
        assert!(app.editors[&did].doc.is_dirty());

        let _ = app.update(Message::RequestCloseWindow(win));
        assert!(app.windows_ui[&win].dirty_close);
        assert_eq!(app.workspace.window_count(), 1);

        let _ = app.update(Message::CancelDirtyClose(win));
        assert!(!app.windows_ui[&win].dirty_close);
        assert!(app.editors[&did].doc.is_dirty());
        assert_eq!(app.workspace.window_count(), 1);
    }

    #[test]
    fn staged_transfer_cancel_restores_source_and_commit_rejects_stale_window() {
        let (mut app, _dir, _file, w1, did, sid) = test_app_with_file();
        app.editors
            .get_mut(&did)
            .unwrap()
            .doc
            .insert_text("// unsaved\n");

        let _ = app.update(Message::Detach {
            window: w1,
            scope: TransferScope::AllPanes,
            staged: true,
        });
        let xfer_id = app.workspace.pending_transfers().next().unwrap().id;
        let w2 = app
            .workspace
            .pending_transfer(xfer_id)
            .unwrap()
            .destination
            .unwrap();
        assert!(app.workspace.is_document_owner(w1, did));
        assert!(app.workspace.is_session_owner(w1, sid));

        let _ = app.update(Message::CancelTransfer(xfer_id));
        assert_eq!(app.workspace.window_count(), 1);
        assert!(app.workspace.is_document_owner(w1, did));
        assert!(app.workspace.is_session_owner(w1, sid));
        assert!(app.editors[&did].doc.is_dirty());
        assert!(app.editors[&did].doc.to_text().starts_with("// unsaved\n"));
        assert!(app.workspace.window(w2).is_none());

        let _ = app.update(Message::Detach {
            window: w1,
            scope: TransferScope::AllPanes,
            staged: true,
        });
        let xfer2 = app.workspace.pending_transfers().next().unwrap().id;
        let w3 = app
            .workspace
            .pending_transfer(xfer2)
            .unwrap()
            .destination
            .unwrap();
        let _ = app.update(Message::CommitTransfer(xfer2));
        assert!(app.workspace.is_document_owner(w3, did));
        assert!(app.workspace.is_session_owner(w3, sid));
        assert!(!app.workspace.is_document_owner(w1, did));

        let rev_before = app.editors[&did].doc.revision();
        let _ = app.handle_editor_key(w1, did, Key::Character("x"), Modifiers::empty(), Some("x"));
        assert_eq!(app.editors[&did].doc.revision(), rev_before);
    }

    #[test]
    fn background_tabs_hibernate_above_limit_and_flush_on_restore() {
        let dir = tempdir().unwrap();
        let launch = Launch::local().unwrap();
        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: vec![],
            close_on_exit: false,
            max_active_override: Some(1),
            config_path: dir.path().join("cfg.json5"),
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: false,
        });
        let win = app.workspace.window_ids()[0];
        let t1 = app.workspace.window(win).unwrap().tabs[0].id;
        let s1 = match app.workspace.window(win).unwrap().tabs[0].panes()[0].kind {
            PaneKind::Terminal(s) => s,
            _ => panic!("expected terminal"),
        };

        let _ = app.update(Message::NewTab(win));
        let t2 = app.workspace.window(win).unwrap().tabs[1].id;
        let s2 = match app.workspace.window(win).unwrap().tabs[1].panes()[0].kind {
            PaneKind::Terminal(s) => s,
            _ => panic!("expected terminal"),
        };
        let _ = app.update(Message::NewTab(win));
        let s3 = match app.workspace.window(win).unwrap().tabs[2].panes()[0].kind {
            PaneKind::Terminal(s) => s,
            _ => panic!("expected terminal"),
        };

        assert_eq!(app.terminals[&s3].activity, ActivityState::Foreground);
        assert_eq!(app.terminals[&s2].activity, ActivityState::Hibernated);
        assert_eq!(app.terminals[&s1].activity, ActivityState::Hibernated);
        assert_eq!(app.hibernated_count(win), 2);

        app.terminals
            .get_mut(&s1)
            .unwrap()
            .queue_hibernated(b"hello from background".to_vec());
        assert_eq!(app.terminals[&s1].hibernated_bytes, 21);

        let _ = app.update(Message::SelectTab(win, t1));
        assert_eq!(app.terminals[&s1].activity, ActivityState::Foreground);
        assert_eq!(app.terminals[&s1].hibernated_bytes, 0);
        assert_eq!(app.terminals[&s3].activity, ActivityState::Hibernated);

        let _ = app.update(Message::SelectTab(win, t2));
        assert_eq!(app.terminals[&s2].activity, ActivityState::Foreground);
        assert_eq!(app.terminals[&s1].activity, ActivityState::Hibernated);
    }

    #[test]
    fn nested_split_extract_and_unsplit_in_app() {
        let (mut app, _dir, _file, win, did, _sid) = test_app_with_file();
        let tab1 = app.workspace.window(win).unwrap().tabs[0].id;
        let editor_pane = app
            .workspace
            .window(win)
            .unwrap()
            .focused_pane()
            .unwrap()
            .id;

        let _ = app.update(Message::SplitPane {
            window: win,
            target: editor_pane,
            direction: SplitDirection::Vertical,
        });
        assert_eq!(app.workspace.window(win).unwrap().tabs[0].pane_count(), 3);

        app.editors
            .get_mut(&did)
            .unwrap()
            .doc
            .insert_text("// kept\n");
        let _ = app.update(Message::ExtractPane(win, editor_pane));
        assert_eq!(app.workspace.window(win).unwrap().tabs.len(), 2);
        assert!(app.editors[&did].doc.is_dirty());
        assert!(app.workspace.is_document_owner(win, did));

        let keep = app
            .workspace
            .window(win)
            .unwrap()
            .tab(tab1)
            .unwrap()
            .focused;
        let _ = app.update(Message::UnsplitTab(win, tab1, keep));
        assert_eq!(
            app.workspace
                .window(win)
                .unwrap()
                .tab(tab1)
                .unwrap()
                .pane_count(),
            1
        );
        app.workspace.check_invariants().unwrap();
    }

    #[test]
    fn theme_switching_custom_theme_editor_and_json5_hot_reload() {
        let dir = tempdir().unwrap();
        let cfg = dir.path().join("config.json5");
        let launch = Launch::local().unwrap();
        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: vec![],
            close_on_exit: false,
            max_active_override: None,
            config_path: cfg.clone(),
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: false,
        });
        let win = app.workspace.window_ids()[0];

        // Switch to a light built-in theme and verify persistence.
        let _ = app.update(Message::SelectTheme("github-light".to_owned()));
        assert_eq!(app.palette, builtin_theme("github-light").unwrap().palette);
        assert!(cfg.exists());

        // Create and save a custom theme through the editor draft.
        let _ = app.update(Message::CustomThemeNameChanged(win, "amber-dev".to_owned()));
        let _ = app.update(Message::CustomThemeTokenChanged(
            win,
            "accent".to_owned(),
            "#ff9900".to_owned(),
        ));
        let _ = app.update(Message::SaveCustomTheme(win));
        assert_eq!(app.settings_store.current().theme, "amber-dev");
        assert_eq!(app.palette.accent.to_hex(), "#ff9900");

        // External invalid JSON5 edit -> keeps amber-dev active and records error.
        fs::write(&cfg, "{ theme: 'nord', invalid: [ }").unwrap();
        let _ = app.update(Message::ReloadConfigNow);
        assert_eq!(app.settings_store.current().theme, "amber-dev");
        assert!(app.settings_store.last_error().is_some());

        // Repair config.json5 externally -> switches live to nord and clears error.
        fs::write(&cfg, "{ theme: 'nord', fontSize: 17 }\n").unwrap();
        let _ = app.update(Message::ReloadConfigNow);
        assert_eq!(app.settings_store.current().theme, "nord");
        assert_eq!(app.palette, builtin_theme("nord").unwrap().palette);
        assert_eq!(app.font_size, 17.0);
        assert!(app.settings_store.last_error().is_none());
    }

    #[test]
    fn tab_strip_keeps_active_tab_and_actions_in_bounds() {
        for width in [400.0, 465.0, 700.0, 1000.0, 1920.0] {
            for count in 1..=40 {
                for active in 0..count {
                    let (visible, cell) = visible_tabs(width, count, active);
                    assert!(visible.contains(&active) && visible.end <= count);
                    let toolbar = if visible.len() < count { 163.0 } else { 98.0 };
                    assert!(
                        cell >= 116.0 && (cell + 1.0) * visible.len() as f32 + toolbar <= width
                    );
                }
            }
        }
    }

    #[test]
    fn palette_navigates_all_matches_and_keeps_empty_search_open() {
        let (mut app, _dir, _, win, _, _) = test_app_with_file();
        app.windows_ui.get_mut(&win).unwrap().window_size = IcedSize::new(400.0, 300.0);
        let _ = app.open_palette(win, PaletteMode::Commands);
        let count = app.palette_items_for(win).len();
        assert!(count > 12);
        let selected = |app: &App| app.windows_ui[&win].palette.as_ref().unwrap().selected;
        let _ = app.handle_key(win, press(Named::PageDown));
        assert_eq!(selected(&app), 2);
        let _ = app.handle_key(win, press(Named::End));
        assert_eq!(selected(&app), count - 1);
        let _ = app.handle_key(win, press(Named::ArrowDown));
        assert_eq!(selected(&app), 0);
        for _ in 0..4 {
            let _ = app.update(Message::PaletteMove(win, PaletteMove::Wheel(0.25)));
        }
        assert_eq!(selected(&app), 1);
        let _ = app.handle_palette_key(
            win,
            Key::Character("z"),
            Modifiers::empty(),
            Some("zzzzzzzz"),
        );
        let _ = app.handle_key(win, press(Named::Enter));
        assert_eq!(selected(&app), 0);
        assert!(app.palette_items_for(win).is_empty());
        let _ = app.update(Message::PaletteClear(win));
        assert_eq!(app.palette_items_for(win).len(), count);
        let _ = app.open_palette(win, PaletteMode::Files);
        let files = (0..40).map(|n| format!("sub/example{n}.rs")).collect();
        let _ = app.update(Message::PaletteFilesScanned(
            win,
            app.windows_ui[&win].scan_id,
            _dir.path().to_owned(),
            files,
        ));
        assert_eq!(app.palette_items_for(win).len(), 40);
        let _ = app.handle_key(win, press(Named::ArrowUp));
        assert_eq!(selected(&app), 39);
    }

    #[test]
    fn tab_picker_selects_by_title_and_number_in_the_current_window() {
        let (mut app, _dir, _, win, _, _) = test_app_with_file();
        let first = app.workspace.window(win).unwrap().active_tab.unwrap();
        app.workspace.rename_tab(win, first, Some("İzmir".into()));
        let _ = app.update(Message::NewTab(win));
        let second = app.workspace.window(win).unwrap().active_tab.unwrap();
        assert_ne!(first, second);
        for (query, target) in [("izmir", first), ("2", second)] {
            let _ = app.update(Message::TogglePalette(win, PaletteMode::Tabs));
            let _ =
                app.handle_palette_key(win, Key::Character(query), Modifiers::empty(), Some(query));
            let _ = app.handle_key(win, press(Named::Enter));
            assert_eq!(app.workspace.window(win).unwrap().active_tab, Some(target));
            assert!(app.windows_ui[&win].palette.is_none());
        }
    }

    #[test]
    fn switcher_distinguishes_project_folders_and_preserves_renamed_tabs() {
        let (mut app, dir, _, win, _, sid) = test_app_with_file();
        let term = app.terminals.get_mut(&sid).unwrap();
        term.launch.program = "bash".into();
        term.screen.title = "Bash".into();
        term.launch.cwd = dir.path().join("Atlas/src");
        let first = term.navigation_title(&term.launch.cwd, true);
        let second = term.navigation_title(&dir.path().join("Orion/src"), true);
        assert!(first.contains("Atlas"));
        assert!(second.contains("Orion"));
        let tab = app.workspace.window(win).unwrap().active_tab.unwrap();
        app.workspace.rename_tab(win, tab, Some("Project X".into()));
        let mut panes = app.pane_entries(win);
        assert!(panes.iter().all(|pane| pane.title.starts_with("Project X")));
        let shell = panes
            .iter_mut()
            .find(|pane| matches!(pane.status, PaneStatus::Terminal { .. }))
            .unwrap();
        shell.status = PaneStatus::Terminal {
            running: true,
            job: Some("test-runner".into()),
        };
        assert!(shell.score("test-runner").is_some());
    }

    #[test]
    fn switcher_finds_split_panes_by_folder_shell_and_unsaved_file() {
        let (mut app, dir, _, win, did, sid) = test_app_with_file();
        let editor = app.focused_pane(win).unwrap().id;
        app.editors
            .get_mut(&did)
            .unwrap()
            .doc
            .insert_text("// pending");
        let term = app.terminals.get_mut(&sid).unwrap();
        term.launch.cwd = dir.path().join("engine-room");
        term.launch.program = "my-shell".into();
        term.screen.title = "Build".into();
        let _ = app.update(Message::NewTab(win));
        let shortcut = || {
            key_ev(
                Key::Character("o".into()),
                Physical::Code(Code::KeyO),
                Modifiers::CTRL | Modifiers::SHIFT,
                None,
            )
        };
        let _ = app.handle_key(win, shortcut());
        let panes = &app.windows_ui[&win].palette.as_ref().unwrap().panes;
        assert_eq!(panes.len(), 3);
        assert!(panes[0].current);
        assert_eq!(panes[1].id, editor);
        assert!(matches!(
            panes[1].status,
            PaneStatus::Editor { dirty: true }
        ));
        let terminal = panes[2].id;
        for q in ["engine-room", "my-shell", "Build", "1.1"] {
            let _ = app.update(Message::PaletteClear(win));
            let _ = app.handle_palette_key(win, Key::Character(q), Modifiers::empty(), Some(q));
            assert!(
                matches!(app.palette_items_for(win).first(), Some(PaletteItem::Pane(p)) if p.id == terminal)
            );
        }
        let _ = app.handle_key(win, press(Named::Enter));
        assert_eq!(app.focused_pane(win).unwrap().kind, PaneKind::Terminal(sid));
        let _ = app.handle_key(win, shortcut());
        let _ = app.handle_palette_key(
            win,
            Key::Character("n"),
            Modifiers::empty(),
            Some("notes.rs"),
        );
        let _ = app.handle_key(win, press(Named::Enter));
        assert_eq!(app.focused_pane(win).unwrap().id, editor);
        assert!(app.editors[&did].doc.is_dirty());
    }

    #[test]
    fn switcher_keeps_recent_order_and_completes_identical_titles_without_losing_focus() {
        let (mut app, _dir, _, win, _, _) = test_app_with_file();
        let first = app.workspace.window(win).unwrap().active_tab.unwrap();
        let _ = app.update(Message::NewTab(win));
        let _ = app.update(Message::NewTab(win));
        let _ = app.update(Message::SelectTab(win, first));
        let _ = app.open_palette(win, PaletteMode::Tabs);
        let entries = &app.windows_ui[&win].palette.as_ref().unwrap().panes;
        assert_eq!(
            entries.iter().map(|p| p.tab).collect::<Vec<_>>(),
            [1, 1, 3, 2]
        );
        let target = entries[3].id;
        let _ = app.handle_key(win, press(Named::End));
        let _ = app.handle_key(win, press(Named::Tab));
        let _ = app.handle_key(win, press(Named::Enter));
        assert_eq!(app.focused_pane(win).unwrap().id, target);
    }

    #[test]
    fn quick_open_resolves_terminal_editor_and_remote_contexts() {
        let (mut app, dir, _, win, did, sid) = test_app_with_file();
        let repo = dir.path().join("worktree");
        let package = repo.join("engine");
        let src = package.join("src");
        fs::create_dir_all(&src).unwrap();
        assert_eq!(project_root(&src), src);
        fs::write(package.join("Cargo.toml"), "").unwrap();
        assert_eq!(project_root(&src), package);
        fs::write(repo.join(".git"), "gitdir: elsewhere").unwrap();
        app.editors
            .get_mut(&did)
            .unwrap()
            .doc
            .set_path(src.join("lib.rs"));
        assert_eq!(project_root(&app.quick_open_start(win)), repo);
        let term_dir = dir.path().join("another");
        app.terminals.get_mut(&sid).unwrap().launch.cwd = term_dir.clone();
        app.editors.get_mut(&did).unwrap().remote = Some(RemoteDocTarget {
            host_id: "host".into(),
            host_label: "Remote".into(),
            connection_id: 1,
            remote_path: "/remote/lib.rs".into(),
        });
        assert_eq!(app.quick_open_start(win), term_dir);
        let terminal = app.workspace.window(win).unwrap().all_panes()[0].id;
        let _ = app.update(Message::FocusPane(win, terminal));
        assert_eq!(app.quick_open_start(win), term_dir);
    }

    #[test]
    fn quick_open_rejects_late_scans_and_keeps_same_named_files_separate() {
        let (mut app, dir, _, win, _, _) = test_app_with_file();
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        for project in [&a, &b] {
            fs::create_dir(project).unwrap();
            fs::write(project.join("same.txt"), "demo").unwrap();
        }
        app.recent_files
            .record(a.join("same.txt").to_string_lossy().into_owned());
        let _ = app.open_palette(win, PaletteMode::Files);
        let stale = app.windows_ui[&win].scan_id;
        let _ = app.update(Message::PaletteClose(win));
        let _ = app.open_palette(win, PaletteMode::Files);
        let current = app.windows_ui[&win].scan_id;
        let _ = app.update(Message::PaletteFilesScanned(
            win,
            current,
            b.clone(),
            scan_workspace_files(&b),
        ));
        let _ = app.update(Message::PaletteFilesScanned(
            win,
            stale,
            a.clone(),
            scan_workspace_files(&a),
        ));
        assert_eq!(
            app.windows_ui[&win].palette.as_ref().unwrap().root.as_ref(),
            Some(&b)
        );
        assert!(matches!(
            app.palette_items_for(win).as_slice(),
            [PaletteItem::File { recent: false, .. }]
        ));
        let _ = app.handle_key(win, press(Named::Enter));
        assert!(
            app.editors
                .values()
                .any(|e| e.doc.path() == Some(b.join("same.txt").as_path()))
        );
        assert_eq!(Path::new(&app.recent_files.items()[0]), b.join("same.txt"));
    }

    #[test]
    fn workspace_browser_reveals_entries_beyond_the_first_batch() {
        let (mut app, dir, _, win, _, _) = test_app_with_file();
        for n in 0..90 {
            fs::write(dir.path().join(format!("item-{n}")), "").unwrap();
        }
        let _ = app.update(Message::WorkspaceFollowCwd(win));
        let browser = &app.windows_ui[&win].browser;
        assert!(browser.visible_entries < browser.entries.len());
        let _ = app.update(Message::WorkspaceShowMore(win));
        let browser = &app.windows_ui[&win].browser;
        assert_eq!(browser.visible_entries, browser.entries.len());
    }

    #[test]
    fn palette_fuzzy_search_right_arrow_completion_recents_and_file_open() {
        let dir = tempdir().unwrap();
        let sub = dir.path().join("src");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("notes.rs"), "pub fn ok() {}\n").unwrap();
        let mut launch = Launch::local().unwrap();
        launch.cwd = dir.path().to_path_buf();
        let cfg = dir.path().join("config.json5");
        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: vec![],
            close_on_exit: false,
            max_active_override: None,
            config_path: cfg,
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: false,
        });
        let win = app.workspace.window_ids()[0];

        // Open Command Palette, filter "theme: github l", right-arrow complete, and run.
        let _ = app.execute_command(win, Command::TogglePaletteCommands);
        assert!(app.windows_ui[&win].palette.is_some());
        let _ = app.handle_palette_key(
            win,
            Key::Character("t"),
            Modifiers::empty(),
            Some("Theme: GitHub L"),
        );
        let items = app.palette_items_for(win);
        assert_eq!(items[0].completion_target(), "Theme: GitHub Light");
        assert_eq!(
            app.windows_ui[&win]
                .palette
                .as_ref()
                .unwrap()
                .completion_ghost(&items)
                .as_deref(),
            Some("ight")
        );
        let _ =
            app.handle_palette_key(win, Key::Named(Named::ArrowRight), Modifiers::empty(), None);
        assert_eq!(
            app.windows_ui[&win].palette.as_ref().unwrap().query,
            "Theme: GitHub Light"
        );
        let _ = app.handle_palette_key(win, Key::Named(Named::Enter), Modifiers::empty(), None);
        assert!(app.windows_ui[&win].palette.is_none());
        assert_eq!(app.palette, builtin_theme("github-light").unwrap().palette);
        assert_eq!(app.recent_commands.items()[0], "theme:github-light");

        // Open Quick Open Files, supply scanned files, fuzzy-filter, and open src/notes.rs.
        let _ = app.execute_command(win, Command::TogglePaletteFiles);
        let scanned = scan_workspace_files(dir.path());
        let _ = app.update(Message::PaletteFilesScanned(
            win,
            app.windows_ui[&win].scan_id,
            dir.path().to_owned(),
            scanned,
        ));
        let _ = app.handle_palette_key(win, Key::Character("n"), Modifiers::empty(), Some("notes"));
        let _ = app.handle_palette_key(win, Key::Named(Named::Enter), Modifiers::empty(), None);
        assert_eq!(app.editors.len(), 1);
        assert_eq!(
            Path::new(&app.recent_files.items()[0]),
            sub.join("notes.rs")
        );
    }

    #[test]
    fn configurable_keybindings_hot_reload_and_focus_conflict_resolution() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("notes.rs");
        fs::write(&file, "fn main() {}\n").unwrap();
        let cfg = dir.path().join("config.json5");
        fs::write(
            &cfg,
            r#"{
              keybindings: {
                "ctrl+shift+l": "tab:new",
                "terminal:ctrl+g": "split:horizontal",
                "editor:ctrl+g": "split:vertical",
              },
            }"#,
        )
        .unwrap();
        let mut launch = Launch::local().unwrap();
        launch.cwd = dir.path().to_path_buf();
        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: vec![file],
            close_on_exit: false,
            max_active_override: None,
            config_path: cfg.clone(),
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: true,
        });
        let win = app.workspace.window_ids()[0];

        // Custom binding ctrl+shift+l opens a second tab.
        let _ = app.handle_key(
            win,
            keyboard::Event::KeyPressed {
                key: Key::Character("l".into()),
                modified_key: Key::Character("L".into()),
                physical_key: keyboard::key::Physical::Unidentified(
                    keyboard::key::NativeCode::Unidentified,
                ),
                location: keyboard::Location::Standard,
                modifiers: Modifiers::CTRL | Modifiers::SHIFT,
                text: None,
                repeat: false,
            },
        );
        assert_eq!(app.workspace.window(win).unwrap().tabs.len(), 2);

        // Switch back to Tab 1 (editor focused) -> ctrl+g resolves to split:vertical.
        let t1 = app.workspace.window(win).unwrap().tabs[0].id;
        let _ = app.update(Message::SelectTab(win, t1));
        assert!(matches!(
            app.focused_pane(win).unwrap().kind,
            PaneKind::Editor(_)
        ));
        let stroke_g = KeyStroke::parse("ctrl+g").unwrap();
        assert_eq!(
            app.keymap.resolve(&stroke_g, Some(FocusContext::Editor)),
            Some(Command::SplitVertical)
        );
        assert_eq!(
            app.keymap.resolve(&stroke_g, Some(FocusContext::Terminal)),
            Some(Command::SplitHorizontal)
        );

        // Invalid JSON5 preserves the previously loaded custom keybindings.
        fs::write(&cfg, "{ keybindings: { broken }").unwrap();
        let _ = app.update(Message::ReloadConfigNow);
        assert!(app.settings_store.last_error().is_some());
        assert_eq!(
            app.keymap.resolve(
                &KeyStroke::parse("ctrl+shift+l").unwrap(),
                Some(FocusContext::Terminal)
            ),
            Some(Command::NewTab)
        );
    }

    #[test]
    fn activate_link_opens_spaced_file_at_line_and_col() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("my notes.rs");
        fs::write(&file, "line1\nline2\nline3 abcdef\n").unwrap();
        let mut launch = Launch::local().unwrap();
        launch.cwd = dir.path().to_path_buf();
        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: vec![],
            close_on_exit: false,
            max_active_override: None,
            config_path: dir.path().join("config.json5"),
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: false,
        });
        let win = app.workspace.window_ids()[0];
        let _ = app.update(Message::ActivateLink(
            win,
            LinkTarget::FilePath {
                path: file,
                line: Some(3),
                col: Some(7),
            },
        ));
        assert_eq!(app.editors.len(), 1);
        let ed = app.editors.values().next().unwrap();
        assert_eq!(ed.doc.cursor_line_col_1based(), (3, 7));
    }

    #[test]
    fn sidebar_tab_position_and_help_overlays_work_and_persist() {
        let dir = tempdir().unwrap();
        let cfg = dir.path().join("config.json5");
        let launch = Launch::local().unwrap();
        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: vec![],
            close_on_exit: false,
            max_active_override: None,
            config_path: cfg.clone(),
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: false,
        });
        let win = app.workspace.window_ids()[0];

        assert!(!app.settings_store.current().sidebar_open);
        let _ = app.execute_command(win, Command::ToggleSidebar);
        assert!(app.settings_store.current().sidebar_open);
        let _ = app.update(Message::ToggleSidebarPlacement);
        assert_eq!(
            app.settings_store.current().sidebar_placement,
            SidebarPlacement::Left
        );
        let _ = app.update(Message::MoveSidebarPanel("git".to_owned(), -1));
        assert_eq!(app.settings_store.current().sidebar_panels_order[1], "git");

        let _ = app.execute_command(win, Command::CycleTabBarPosition);
        assert_eq!(
            app.settings_store.current().tab_bar_position,
            TabBarPosition::Left
        );

        let _ = app.execute_command(win, Command::ShowWelcome);
        assert_eq!(
            app.windows_ui[&win].help_overlay,
            Some(HelpOverlay::Welcome)
        );
        let _ = app.execute_command(win, Command::ShowAbout);
        assert_eq!(app.windows_ui[&win].help_overlay, Some(HelpOverlay::About));
        let _ = app.update(Message::GlobalEscape);
        assert_eq!(app.windows_ui[&win].help_overlay, None);
    }

    fn test_sleep_launch(cwd: &Path) -> Launch {
        let mut launch = Launch::local().unwrap();
        launch.cwd = cwd.to_path_buf();
        #[cfg(windows)]
        {
            launch.program = "cmd.exe".into();
            launch.args = vec!["/C".into(), "ping -n 30 127.0.0.1 > NUL".into()];
        }
        #[cfg(not(windows))]
        {
            launch.program = "/bin/sh".into();
            launch.args = vec!["-c".into(), "sleep 30".into()];
        }
        launch
    }

    #[test]
    fn staged_restore_rolls_back_pty_children_pauses_autosave_and_recovers_on_retry() {
        let dir = tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let launch = test_sleep_launch(dir.path());

        let (mut app, _) = App::boot(BootConfig {
            launch: launch.clone(),
            edit_paths: vec![],
            close_on_exit: false,
            max_active_override: Some(8),
            config_path: dir.path().join("config.json5"),
            data_path: data_dir.clone(),
            state_path: dir.path().join("state"),
            has_cli_override: true,
        });
        let win = app.workspace.window_ids()[0];
        let original_tab_id = app.workspace.window(win).unwrap().tabs[0].id;

        // Snapshot containing 3 terminals across 2 tabs.
        let target = WorkspaceSnapshot {
            schema_version: SESSION_SCHEMA_VERSION,
            active_tab_index: Some(1),
            tabs: vec![
                SnapshotTab {
                    id: "t1".into(),
                    label: Some("one".into()),
                    focused_leaf: "p1".into(),
                    root: SnapshotNode::Branch {
                        direction: SplitDirection::Horizontal,
                        sizes: vec![0.5, 0.5],
                        children: vec![
                            SnapshotNode::Leaf {
                                id: "p1".into(),
                                pane: SnapshotPane::Terminal {
                                    cwd: Some(dir.path().to_path_buf()),
                                    program: None,
                                    args: vec![],
                                },
                            },
                            SnapshotNode::Leaf {
                                id: "p2".into(),
                                pane: SnapshotPane::Terminal {
                                    cwd: Some(dir.path().to_path_buf()),
                                    program: None,
                                    args: vec![],
                                },
                            },
                        ],
                    },
                },
                SnapshotTab {
                    id: "t2".into(),
                    label: Some("two".into()),
                    focused_leaf: "p3".into(),
                    root: SnapshotNode::Leaf {
                        id: "p3".into(),
                        pane: SnapshotPane::Terminal {
                            cwd: Some(dir.path().to_path_buf()),
                            program: None,
                            args: vec![],
                        },
                    },
                },
            ],
        };
        let session_path = data_dir.join("session.json");
        fs::create_dir_all(&data_dir).unwrap();
        let original_file = target.to_json_string();
        fs::write(&session_path, &original_file).unwrap();

        // Fail PTY #2 of 3 during staged restore and capture spawned PID of PTY #1.
        let mut spawned_pids = Vec::new();
        let err = app
            .restore_snapshot_staged_inner(win, &target, true, Some(1), &mut |pid| {
                if let Some(p) = pid {
                    spawned_pids.push(p);
                }
            })
            .unwrap_err();
        assert!(err.contains("terminal #2"));
        assert_eq!(spawned_pids.len(), 1);

        // Staged PTY #1 must have been killed & reaped immediately on rollback.
        #[cfg(target_os = "linux")]
        {
            let pid = spawned_pids[0];
            let proc_stat = PathBuf::from(format!("/proc/{pid}/stat"));
            assert!(
                !proc_stat.exists(),
                "leaked staged PTY child process pid={pid} still exists"
            );
        }

        // Prior layout retained untouched, autosave paused, recovery banner armed.
        assert_eq!(app.workspace.window(win).unwrap().tabs.len(), 1);
        assert_eq!(
            app.workspace.window(win).unwrap().tabs[0].id,
            original_tab_id
        );
        assert!(app.session_store.autosave_paused);
        assert!(app.pending_recovery.is_some());

        // Mutating layout while paused must NOT overwrite session.json on disk.
        let _ = app.update(Message::NewTab(win));
        app.session_store.flush();
        assert_eq!(fs::read_to_string(&session_path).unwrap(), original_file);

        // Retry succeeds cleanly, restores all 3 terminals across 2 tabs, and resumes autosave.
        let _ = app.update(Message::RetryRecovery(win));
        assert!(app.pending_recovery.is_none());
        assert!(!app.session_store.autosave_paused);
        let state = app.workspace.window(win).unwrap();
        assert_eq!(state.tabs.len(), 2);
        assert_eq!(state.tabs[0].pane_count(), 2);
        assert_eq!(state.tabs[1].pane_count(), 1);
        assert_eq!(state.active_tab, Some(state.tabs[1].id));
        app.workspace.check_invariants().unwrap();
    }

    #[test]
    fn explicit_adoption_resumes_autosave_even_without_layout_change() {
        let dir = tempdir().unwrap();
        let data_dir = dir.path().join("data");
        fs::create_dir_all(&data_dir).unwrap();
        let session_path = data_dir.join("session.json");
        let corrupt = "{ schemaVersion: 1, broken: [ }";
        fs::write(&session_path, corrupt).unwrap();

        let mut launch = Launch::local().unwrap();
        launch.cwd = dir.path().to_path_buf();
        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: vec![],
            close_on_exit: false,
            max_active_override: Some(8),
            config_path: dir.path().join("config.json5"),
            data_path: data_dir,
            state_path: dir.path().join("state"),
            has_cli_override: false,
        });
        let win = app.workspace.window_ids()[0];
        assert!(app.pending_recovery.is_some());
        assert!(app.session_store.autosave_paused);
        assert_eq!(app.workspace.window(win).unwrap().tabs.len(), 1);
        assert_eq!(fs::read_to_string(&session_path).unwrap(), corrupt);

        // Adopt without changing layout -> clears recovery, resumes autosave, overwrites session.json.
        let _ = app.update(Message::AdoptCurrentLayout(win));
        assert!(app.pending_recovery.is_none());
        assert!(!app.session_store.autosave_paused);
        let saved = app.session_store.load_session().unwrap().unwrap();
        assert_eq!(saved.tabs.len(), 1);
    }

    #[test]
    fn empty_saved_session_restores_empty_without_fallback_terminal() {
        let dir = tempdir().unwrap();
        let data_dir = dir.path().join("data");
        fs::create_dir_all(&data_dir).unwrap();
        fs::write(
            data_dir.join("session.json"),
            WorkspaceSnapshot::empty().to_json_string(),
        )
        .unwrap();

        let mut launch = Launch::local().unwrap();
        launch.cwd = dir.path().to_path_buf();
        let (app, _) = App::boot(BootConfig {
            launch,
            edit_paths: vec![],
            close_on_exit: false,
            max_active_override: Some(8),
            config_path: dir.path().join("config.json5"),
            data_path: data_dir,
            state_path: dir.path().join("state"),
            has_cli_override: false,
        });
        let win = app.workspace.window_ids()[0];
        assert!(app.pending_recovery.is_none());
        assert!(!app.session_store.autosave_paused);
        assert!(app.workspace.window(win).unwrap().tabs.is_empty());
        assert!(app.terminals.is_empty());
    }

    #[test]
    fn named_workspace_save_and_switch_restores_nested_split_and_editor_cursor() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("notes.rs");
        fs::write(&file, "line1\nline2\nline3 abcdef\n").unwrap();
        let launch = test_sleep_launch(dir.path());

        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: vec![],
            close_on_exit: false,
            max_active_override: Some(8),
            config_path: dir.path().join("config.json5"),
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: false,
        });
        let win = app.workspace.window_ids()[0];

        // Build 2-tab layout with split editor positioned at line 3, col 5.
        let _ = app
            .open_file_in_window(win, file.to_str().unwrap())
            .unwrap();
        let did = *app.editors.keys().next().unwrap();
        app.editors
            .get_mut(&did)
            .unwrap()
            .doc
            .set_cursor(Position::new(2, 4), false);
        let _ = app.update(Message::NewTab(win));
        assert_eq!(app.workspace.window(win).unwrap().tabs.len(), 2);

        // Save named workspace "dev" via bottom bar prompt.
        let _ = app.execute_command(win, Command::SaveNamedWorkspace);
        app.insert_text(win, "dev", false);
        let _ = app.handle_key(win, press(Named::Enter));
        assert!(app.session_store.named_workspaces().contains_key("dev"));

        // Verify Command Palette exposes "Workspace: dev".
        let _ = app.execute_command(win, Command::TogglePaletteCommands);
        let _ = app.handle_palette_key(
            win,
            Key::Character("w"),
            Modifiers::empty(),
            Some("Workspace: dev"),
        );
        let items = app.palette_items_for(win);
        assert_eq!(items[0].completion_target(), "Workspace: dev");
        let _ = app.handle_palette_key(win, Key::Named(Named::Escape), Modifiers::empty(), None);

        // Mutate layout to 1 tab, then restore named workspace "dev".
        let tab2 = app.workspace.window(win).unwrap().tabs[1].id;
        let _ = app.update(Message::CloseTab(win, tab2));
        assert_eq!(app.workspace.window(win).unwrap().tabs.len(), 1);

        let _ = app.update(Message::RestoreNamedWorkspace(win, "dev".into()));
        let state = app.workspace.window(win).unwrap();
        assert_eq!(state.tabs.len(), 2);
        assert_eq!(state.tabs[0].pane_count(), 2);
        assert_eq!(state.active_tab, Some(state.tabs[1].id));
        let restored_ed = app.editors.values().next().unwrap();
        assert_eq!(restored_ed.doc.cursor_line_col_1based(), (3, 5));
        app.workspace.check_invariants().unwrap();
    }

    #[test]
    fn shell_profiles_snippets_clipboard_and_history_panels_end_to_end() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("notes.rs");
        fs::write(&file, "alpha beta\n").unwrap();
        let mut launch = Launch::local().unwrap();
        launch.cwd = dir.path().to_path_buf();
        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: vec![file],
            close_on_exit: false,
            max_active_override: Some(8),
            config_path: dir.path().join("config.json5"),
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: true,
        });
        let win = app.workspace.window_ids()[0];

        // 1. Add a shell profile via BottomBar::AddProfile and launch it.
        let _ = app.update(Message::AddProfilePrompt(win));
        app.insert_text(win, "POSIX | /bin/sh -i", false);
        let _ = app.handle_key(win, press(Named::Enter));
        assert_eq!(app.profile_store.profiles().len(), 1);
        let prof_id = app.profile_store.profiles()[0].id.clone();
        let _ = app.update(Message::LaunchShellProfile(win, prof_id));
        assert_eq!(app.workspace.window(win).unwrap().tabs.len(), 2);
        assert_eq!(
            app.workspace.window(win).unwrap().tabs[1].label.as_deref(),
            Some("POSIX")
        );

        // 2. Switch back to Tab 1 (editor focused), add multiline snippet and inject it.
        let t1 = app.workspace.window(win).unwrap().tabs[0].id;
        let _ = app.update(Message::SelectTab(win, t1));
        let _ = app.update(Message::AddSnippetPrompt(win));
        app.insert_text(win, "Banner :: // line1\\n// line2\\n", false);
        let _ = app.handle_key(win, press(Named::Enter));
        assert_eq!(app.snippet_store.snippets().len(), 1);
        let snip_id = app.snippet_store.snippets()[0].id.clone();
        let _ = app.update(Message::InjectSnippet(win, snip_id));
        let ed = app.editors.values().next().unwrap();
        assert!(ed.doc.to_text().starts_with("// line1\n// line2\n"));

        // 3. Clipboard capture on paste + clear.
        let _ = app.update(Message::Paste(win, Some("copied_clip_token".into())));
        assert_eq!(app.clipboard_store.entries().len(), 1);
        assert_eq!(app.clipboard_store.entries()[0].text, "copied_clip_token");
        let _ = app.update(Message::ClearClipboard(win));
        assert!(app.clipboard_store.entries().is_empty());

        // 4. SQLite history search, virtual scrollback pagination, and logging toggle.
        app.history_store
            .start_session("s-hist", "Bash", "~", "/bin/bash", 42_000);
        for i in 1..=50 {
            app.history_store
                .append_chunk("s-hist", 42_000, format!("hist_entry_{i:02}\n"));
        }
        app.history_store.flush();
        let _ = app.update(Message::SelectSidebarPanel(win, "history".into()));
        assert_eq!(app.history_sessions.len(), 1);
        let _ = app.update(Message::ViewHistorySession(win, "s-hist".into()));
        assert!(app.history_viewer.as_ref().unwrap().page.has_more);
        assert_eq!(app.history_viewer.as_ref().unwrap().page.chunks.len(), 40);
        let _ = app.update(Message::LoadOlderScrollback(win));
        assert!(!app.history_viewer.as_ref().unwrap().page.has_more);
        let viewer = app.history_viewer.as_ref().unwrap();
        assert_eq!(viewer.page.chunks.len(), 50);
        let expected: String = (1..=50).map(|i| format!("hist_entry_{i:02}\n")).collect();
        assert_eq!(viewer.output(), expected);
        let _ = app.update(Message::PromoteHistoryViewer(win, PreviewOpenMode::Modal));
        assert_eq!(
            app.windows_ui[&win].preview_modal.as_ref().unwrap().content,
            expected
        );

        let _ = app.execute_command(win, Command::ToggleHistoryLogging);
        assert!(!app.settings_store.current().history_logging_enabled);
    }

    #[test]
    fn workspace_browser_preview_and_superseding_search_jump_to_line_col() {
        let dir = tempdir().unwrap();
        let proj = dir.path().join("project");
        let sub = proj.join("src");
        fs::create_dir_all(&sub).unwrap();
        let target = sub.join("needle.rs");
        fs::write(&target, "fn first() {}\nfn find_me_here() {}\n").unwrap();

        let mut launch = Launch::local().unwrap();
        launch.cwd = proj;
        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: vec![],
            close_on_exit: false,
            max_active_override: Some(8),
            config_path: dir.path().join("config.json5"),
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: false,
        });
        let win = app.workspace.window_ids()[0];

        // Navigate into src/, preview needle.rs, then go back up.
        let _ = app.update(Message::WorkspaceFollowCwd(win));
        assert!(app.windows_ui[&win].browser.entries[0].is_dir);
        assert_eq!(app.windows_ui[&win].browser.entries[0].name, "src");

        let _ = app.update(Message::WorkspaceEnterDir(win, sub.clone()));
        assert_eq!(app.windows_ui[&win].browser.rel_dir, "src");
        let _ = app.update(Message::WorkspacePreviewFile(win, target.clone()));
        assert!(
            app.windows_ui[&win]
                .browser
                .preview
                .as_ref()
                .unwrap()
                .text
                .contains("find_me_here")
        );
        let _ = app.update(Message::WorkspaceGoUp(win));
        assert!(app.windows_ui[&win].browser.rel_dir.is_empty());

        // Superseding search ignores stale seq results.
        let _ = app.update(Message::WorkspaceSearchPrompt(win));
        app.insert_text(win, "find_me_here", false);
        let _ = app.start_workspace_search(win);
        let current_seq = app.windows_ui[&win].search.seq;
        // Deliver stale seq (current_seq - 1) -> must be ignored!
        let _ = app.update(Message::WorkspaceSearchFinished {
            window: win,
            seq: current_seq - 1,
            outcome: SearchOutcome::Cancelled,
        });
        assert!(app.windows_ui[&win].search.searching);

        // Clicking a search match opens the file and jumps cursor to exact (2, 4).
        let _ = app.update(Message::OpenSearchMatch {
            window: win,
            path: target,
            line: 2,
            col: 4,
        });
        assert_eq!(app.editors.len(), 1);
        let ed = app.editors.values().next().unwrap();
        assert_eq!(ed.doc.cursor_line_col_1based(), (2, 4));
    }

    #[test]
    fn git_source_control_stage_discard_confirm_diff_commit_and_checkout() {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        fs::create_dir(&repo).unwrap();
        let run_git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .args(args)
                .current_dir(&repo)
                .env("GIT_AUTHOR_NAME", "Vet")
                .env("GIT_AUTHOR_EMAIL", "vet@local")
                .env("GIT_COMMITTER_NAME", "Vet")
                .env("GIT_COMMITTER_EMAIL", "vet@local")
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?} failed");
        };
        run_git(&["init", "-b", "main"]);
        run_git(&["config", "core.autocrlf", "false"]);
        run_git(&["config", "user.name", "Vet"]);
        run_git(&["config", "user.email", "vet@local"]);
        fs::write(repo.join("a.txt"), "orig a\n").unwrap();
        fs::write(repo.join("b[1].txt"), "orig b\n").unwrap();
        run_git(&["add", "-A"]);
        run_git(&["commit", "-m", "Init"]);
        run_git(&["branch", "dev"]);

        fs::write(repo.join("a.txt"), "edited a\n").unwrap();
        fs::write(repo.join("b[1].txt"), "edited b\n").unwrap();

        let mut launch = Launch::local().unwrap();
        launch.cwd = repo.clone();
        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: vec![],
            close_on_exit: false,
            max_active_override: Some(8),
            config_path: dir.path().join("config.json5"),
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: false,
        });
        let win = app.workspace.window_ids()[0];

        let _ = app.update(Message::SelectSidebarPanel(win, "git".into()));
        let st = app.windows_ui[&win].git.status.as_ref().unwrap();
        assert_eq!(st.branch, "main");
        assert_eq!(st.unstaged.len(), 2);

        // Stage ONLY bracketed file b[1].txt and inspect staged diff overlay.
        let _ = app.update(Message::GitStageFile(win, "b[1].txt".into()));
        let _ = app.update(Message::GitOpenDiff {
            window: win,
            path: "b[1].txt".into(),
            staged: true,
            untracked: false,
        });
        assert_eq!(app.windows_ui[&win].git.diff.as_ref().unwrap().added, 1);
        let _ = app.update(Message::GlobalEscape);
        assert!(app.windows_ui[&win].git.diff.is_none());

        // Tracked discard requires confirmation: request -> cancel preserves file -> confirm discards only a.txt.
        let _ = app.update(Message::GitRequestDiscard(win, "a.txt".into()));
        assert_eq!(
            app.windows_ui[&win].git.confirm_discard.as_deref(),
            Some("a.txt")
        );
        assert_eq!(
            fs::read_to_string(repo.join("a.txt")).unwrap(),
            "edited a\n"
        );
        let _ = app.update(Message::GitCancelDiscard(win));
        assert!(app.windows_ui[&win].git.confirm_discard.is_none());
        assert_eq!(
            fs::read_to_string(repo.join("a.txt")).unwrap(),
            "edited a\n"
        );

        let _ = app.update(Message::GitRequestDiscard(win, "a.txt".into()));
        let _ = app.update(Message::GitConfirmDiscard(win, "a.txt".into()));
        assert_eq!(fs::read_to_string(repo.join("a.txt")).unwrap(), "orig a\n");

        // Commit staged b[1].txt via BottomBar::GitCommit.
        let _ = app.execute_command(win, Command::GitCommitPrompt);
        app.insert_text(win, "Update bracketed file", false);
        let _ = app.handle_key(win, press(Named::Enter));
        assert_eq!(app.windows_ui[&win].git.commits.len(), 2);
        assert_eq!(
            app.windows_ui[&win].git.commits[0].subject,
            "Update bracketed file"
        );

        // Checkout branch dev.
        let _ = app.update(Message::GitCheckoutBranch(win, "dev".into()));
        assert_eq!(
            app.windows_ui[&win].git.status.as_ref().unwrap().branch,
            "dev"
        );
    }

    #[test]
    fn scripts_panel_editor_tab_completion_replace_and_osc_999_trust_boundary() {
        let dir = tempdir().unwrap();
        let proj = dir.path().join("proj");
        fs::create_dir(&proj).unwrap();
        fs::write(
            proj.join("package.json"),
            r#"{ "scripts": { "check:all": "npm test" } }"#,
        )
        .unwrap();
        let code = proj.join("main.rs");
        fs::write(&code, "let target_symbol = 1;\nlet y = targ").unwrap();
        let sensitive = proj.join(".bashrc");
        fs::write(&sensitive, "export SAFE=1\n").unwrap();

        let outside = tempdir().unwrap();
        let outside_file = outside.path().join("ext.txt");
        fs::write(&outside_file, "external\n").unwrap();

        let mut launch = Launch::local().unwrap();
        launch.cwd = proj.clone();
        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: vec![code.clone()],
            close_on_exit: false,
            max_active_override: Some(8),
            config_path: dir.path().join("config.json5"),
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: true,
        });
        let win = app.workspace.window_ids()[0];
        let sid = *app.terminals.keys().next().unwrap();
        let did = *app.editors.keys().next().unwrap();

        // 1. Native `e` helper installed privately under state/bin/e.
        assert!(dir.path().join("state/bin/e").is_file());

        // 2. Editor Tab accepts inline completion before indenting, and Replace bar replaces all.
        app.editors.get_mut(&did).unwrap().doc.move_doc_end(false);
        let _ = app.handle_editor_key(win, did, Key::Named(Named::Tab), Modifiers::empty(), None);
        assert_eq!(app.editors[&did].doc.line(1), Some("let y = target_symbol"));
        let _ = app.execute_command(win, Command::ReplaceInEditor);
        app.insert_text(win, "target_symbol => renamed_sym", false);
        let _ = app.handle_key(
            win,
            keyboard::Event::KeyPressed {
                key: Key::Named(Named::Enter),
                modified_key: Key::Named(Named::Enter),
                physical_key: keyboard::key::Physical::Unidentified(
                    keyboard::key::NativeCode::Unidentified,
                ),
                location: keyboard::Location::Standard,
                modifiers: Modifiers::SHIFT,
                text: None,
                repeat: false,
            },
        );
        assert_eq!(
            app.editors[&did].doc.to_text(),
            "let renamed_sym = 1;\nlet y = renamed_sym"
        );

        // 3. Scripts panel discovers npm script and launches it in a new tab.
        let _ = app.update(Message::SelectSidebarPanel(win, "scripts".into()));
        assert!(
            app.windows_ui[&win]
                .scripts
                .tasks
                .iter()
                .any(|t| t.name == "check:all")
        );
        let _ = app.update(Message::ScriptsRunTask(win, "npm:check:all".into()));
        assert_eq!(app.workspace.window(win).unwrap().tabs.len(), 2);

        // 4. OSC 999 trusted file opens directly at line:col; sensitive & outside files require confirmation!
        app.handle_osc_edit_request(
            win,
            sid,
            OscEditRequest {
                raw_path: "main.rs".into(),
                line: Some(2),
                col: Some(5),
            },
        );
        assert!(app.windows_ui[&win].pending_osc_edit.is_none());

        app.handle_osc_edit_request(
            win,
            sid,
            OscEditRequest {
                raw_path: ".bashrc".into(),
                line: None,
                col: None,
            },
        );
        assert!(app.windows_ui[&win].pending_osc_edit.is_some());
        let _ = app.update(Message::DismissOscEdit(win));
        assert!(app.windows_ui[&win].pending_osc_edit.is_none());

        app.handle_osc_edit_request(
            win,
            sid,
            OscEditRequest {
                raw_path: outside_file.to_string_lossy().into_owned(),
                line: None,
                col: None,
            },
        );
        assert!(app.windows_ui[&win].pending_osc_edit.is_some());
        let _ = app.update(Message::ConfirmOscEdit(win));
        assert!(app.windows_ui[&win].pending_osc_edit.is_none());
    }

    #[test]
    fn connections_panel_hosts_keyring_trust_remote_editor_and_stale_write_rejection() {
        let dir = tempfile::tempdir().unwrap();
        let proj = dir.path().join("proj");
        fs::create_dir_all(&proj).unwrap();
        let mut launch = Launch::local().unwrap();
        launch.cwd = proj.clone();
        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: vec![],
            close_on_exit: false,
            max_active_override: Some(8),
            config_path: dir.path().join("config.json5"),
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: true,
        });
        let keyring = Arc::new(vet_remote::MemoryKeyring::new());
        app.keyring = Arc::clone(&keyring) as Arc<dyn KeyringBackend>;
        let win = app.workspace.window_ids()[0];

        // 1. Open Connections panel and add a saved SSH host via BottomBar::AddSshHost.
        let _ = app.execute_command(win, Command::AddSshHostPrompt);
        assert_eq!(app.windows_ui[&win].sidebar_panel, "connections");
        app.insert_text(
            win,
            "Prod | ops@127.0.0.1:2222 | key:~/.ssh/id_ed25519",
            false,
        );
        let _ = app.handle_key(win, press(Named::Enter));
        assert_eq!(app.ssh_host_store.hosts().len(), 1);
        let host = app.ssh_host_store.hosts()[0].clone();
        assert_eq!(host.name, "Prod");
        assert_eq!(host.port, 2222);

        // Verify saved JSON contains no plaintext password/passphrase fields.
        let disk = fs::read_to_string(dir.path().join("data/ssh_hosts.json")).unwrap();
        assert!(!disk.contains("password"));
        assert!(!disk.contains("passphrase"));

        // 2. Stage one-shot secret, then toggle Tab to store in OS keyring (and test locked keyring refusal).
        let _ = app.update(Message::RemotePromptSecret(win, host.id.clone()));
        app.insert_text(win, "temp-pass-1", false);
        let _ = app.handle_key(win, press(Named::Enter));
        let taken = app
            .temp_secrets
            .take(
                &host.id,
                &host.profile_fingerprint(),
                SecretKind::Passphrase,
            )
            .unwrap()
            .expect("staged one-shot secret");
        assert_eq!(taken.as_bytes(), b"temp-pass-1");

        // Locked keyring surfaces error without clearing prompt or writing plaintext.
        keyring.set_locked(true);
        let _ = app.update(Message::RemotePromptSecret(win, host.id.clone()));
        let _ = app.handle_key(win, press(Named::Tab)); // switch to keyring mode
        app.insert_text(win, "kr-pass-2", false);
        let _ = app.handle_key(win, press(Named::Enter));
        assert!(matches!(
            app.windows_ui[&win].bar,
            BottomBar::SshSecretPrompt { error: Some(_), .. }
        ));
        keyring.set_locked(false);
        let _ = app.handle_key(win, press(Named::Enter));
        assert_eq!(
            keyring
                .lookup(&host.id, SecretKind::Passphrase)
                .unwrap()
                .as_bytes(),
            b"kr-pass-2"
        );
        assert!(app.ssh_host_store.get(&host.id).unwrap().has_keyring_secret);

        // 3. Unknown host-key verification prompt -> Approve pins key and launches literal-argv SSH tab.
        let raw_key = vet_remote::HostPublicKey::from_parts(
            "ssh-ed25519",
            "AAAAC3NzaC1lZDI1NTE5AAAAIMockKeyBytesForVetNativeUnitTest1234567890A",
        )
        .unwrap();
        app.windows_ui
            .get_mut(&win)
            .unwrap()
            .connections
            .pending_trust = Some(PendingHostTrust {
            host: host.clone(),
            alias: None,
            action: PendingConnectAction::InteractiveSsh,
            decision: TrustDecision::Unknown {
                host_pattern: "[127.0.0.1]:2222".to_owned(),
                presented: raw_key.clone(),
            },
        });
        let tabs_before = app.workspace.window(win).unwrap().tabs.len();
        let _ = app.update(Message::RemoteTrustApprove(win));
        assert_eq!(
            app.workspace.window(win).unwrap().tabs.len(),
            tabs_before + 1
        );
        assert!(matches!(
            app.host_key_store
                .verify("127.0.0.1", 2222, &raw_key)
                .unwrap(),
            TrustDecision::Trusted { .. }
        ));
        // Launched SSH terminal uses strict host-key verification and `--` delimiter.
        let ssh_term = app
            .terminals
            .values()
            .find(|t| t.launch.program == "ssh")
            .expect("ssh terminal launched");
        let arg_strs: Vec<String> = ssh_term
            .launch
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(arg_strs.contains(&"StrictHostKeyChecking=yes".to_owned()));
        assert!(arg_strs.contains(&"--".to_owned()));
        assert_eq!(arg_strs.last().map(String::as_str), Some("ops@127.0.0.1"));

        // 4. Connection-bound remote editor opens with `[SSH:Prod]` prefix and keeps dirty state on stale write error.
        let _ = app.update(Message::RemoteSftpFileLoaded {
            win,
            host_id: host.id.clone(),
            host_label: host.name.clone(),
            result: Ok(RemoteFileContent {
                connection_id: 7,
                path: "/srv/notes#draft.txt".to_owned(),
                content: "remote line 1\n".to_owned(),
            }),
        });
        let (&remote_did, remote_ed) = app.editors.iter().next().expect("remote editor opened");
        assert_eq!(remote_ed.display_title(), "[SSH:Prod] notes#draft.txt");
        assert_eq!(remote_ed.remote.as_ref().map(|r| r.connection_id), Some(7));
        app.editors
            .get_mut(&remote_did)
            .unwrap()
            .doc
            .insert_text("edited ");
        assert!(app.editors[&remote_did].doc.is_dirty());

        // Stale connection write failure leaves document dirty with error notice.
        let stale_err = app
            .sftp_manager
            .write_file(
                &host.id,
                7,
                "/srv/notes#draft.txt",
                b"edited remote line 1\n",
            )
            .expect_err("must reject stale write when disconnected");
        let _ = app.update(Message::DocumentSaved {
            doc: remote_did,
            result: Err(stale_err.to_string()),
        });
        assert!(app.editors[&remote_did].doc.is_dirty());
        assert!(
            app.editors[&remote_did]
                .notice
                .as_deref()
                .unwrap_or("")
                .contains("stale")
        );

        // 5. Verified transfer receipt updates transfer status cleanly.
        let _ = app.update(Message::RemoteSftpTransferDone {
            win,
            label: "Downloaded payload.bin".to_owned(),
            result: Ok(TransferReceipt {
                connection_id: 7,
                local_path: proj.join("payload.bin"),
                remote_path: "/srv/payload.bin".to_owned(),
                bytes: 327_680,
                sha256_hex: "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"
                    .to_owned(),
                verified: true,
            }),
        });
        assert!(
            app.windows_ui[&win]
                .connections
                .sftp_transfer_status
                .as_deref()
                .unwrap_or("")
                .contains("SHA-256 verified")
        );
    }

    #[test]
    fn docker_ports_and_system_monitor_polling_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        let proj = dir.path().join("proj");
        fs::create_dir_all(&proj).unwrap();
        let mut launch = Launch::local().unwrap();
        launch.cwd = proj.clone();
        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: vec![],
            close_on_exit: false,
            max_active_override: Some(8),
            config_path: dir.path().join("config.json5"),
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: true,
        });
        let win = app.workspace.window_ids()[0];
        app.persist_settings_mutation(|s| {
            s.sidebar_open = true;
            s.docker_default_shell = "/bin/sh".to_owned();
        });

        // 1. Docker unavailable state, loaded containers, remove confirmation, and exec terminal tab.
        let _ = app.update(Message::DockerLoaded {
            win,
            containers: Err(DockerError::Unavailable("socket missing".to_owned())),
            images: Err(DockerError::Unavailable("socket missing".to_owned())),
        });
        assert!(app.windows_ui[&win].docker.unavailable.is_some());

        let container = DockerContainer {
            id: "c1".to_owned(),
            name: "web-api".to_owned(),
            image: "nginx:1.27".to_owned(),
            state: vet_platform::ContainerState::Running,
            status: "Up 10m".to_owned(),
            ports_raw: "0.0.0.0:8080->80/tcp".to_owned(),
            published_ports: vet_platform::parse_published_ports("0.0.0.0:8080->80/tcp"),
            created: "2026-12-18".to_owned(),
        };
        let _ = app.update(Message::DockerLoaded {
            win,
            containers: Ok(vec![container]),
            images: Ok(vec![]),
        });
        assert!(app.windows_ui[&win].docker.unavailable.is_none());
        assert_eq!(app.windows_ui[&win].docker.containers.len(), 1);

        let _ = app.update(Message::DockerRequestRemove(win, "web-api".to_owned()));
        assert_eq!(
            app.windows_ui[&win].docker.confirm_remove.as_deref(),
            Some("web-api")
        );
        let _ = app.update(Message::DockerCancelRemove(win));
        assert!(app.windows_ui[&win].docker.confirm_remove.is_none());

        let tabs_before = app.workspace.window(win).unwrap().tabs.len();
        let _ = app.update(Message::DockerExecContainer(win, "web-api".to_owned()));
        assert_eq!(
            app.workspace.window(win).unwrap().tabs.len(),
            tabs_before + 1
        );
        let exec_term = app
            .terminals
            .values()
            .find(|t| t.launch.program == "docker")
            .expect("docker exec terminal launched");
        let exec_args: Vec<String> = exec_term
            .launch
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(exec_args, vec!["exec", "-it", "--", "web-api", "/bin/sh"]);

        // 2. Ports panel discovers live disposable TCP listener, confirms stop, and removes it.
        use std::io::{BufRead, BufReader};
        let mut child = std::process::Command::new("python3")
            .args([
                "-c",
                "import socket, time; s=socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); s.bind(('127.0.0.1', 0)); s.listen(1); print(s.getsockname()[1], flush=True); time.sleep(30)",
            ])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn disposable listener");
        let pid = child.id();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let port: u16 = line.trim().parse().unwrap();

        let _ = app.update(Message::SelectSidebarPanel(win, "ports".to_owned()));
        let found = app.windows_ui[&win]
            .ports
            .listeners
            .iter()
            .find(|p| p.pid == Some(pid) && p.port == port)
            .cloned()
            .expect("disposable listener listed in ports panel");

        // Cancel leaves process alive; confirm stops it cleanly.
        let _ = app.update(Message::PortsRequestStop(win, found.clone()));
        assert!(app.windows_ui[&win].ports.confirm_stop.is_some());
        let _ = app.update(Message::PortsCancelStop(win));
        assert!(child.try_wait().unwrap().is_none());

        let _ = app.update(Message::PortsRequestStop(win, found));
        let _ = app.update(Message::PortsConfirmStop(win));
        let _ = child.wait();
        assert!(
            !app.windows_ui[&win]
                .ports
                .listeners
                .iter()
                .any(|p| p.pid == Some(pid) && p.port == port)
        );

        // 3. System monitor starts polling when subscribed and stops completely after the last subscriber leaves.
        assert_eq!(app.system_subscriber_count(), 0);
        assert!(!app.system_state.polling_active);
        let _ = app.update(Message::SelectSidebarPanel(win, "system".to_owned()));
        assert_eq!(app.system_subscriber_count(), 1);
        assert!(app.system_state.polling_active);
        assert!(app.system_state.snapshot.is_some());
        let samples_after_open = app.system_monitor.sample_count();
        assert!(samples_after_open >= 1);

        // Switch away from system panel -> subscriber count drops to 0 and polling stops!
        let _ = app.update(Message::SelectSidebarPanel(win, "workspace".to_owned()));
        assert_eq!(app.system_subscriber_count(), 0);
        assert!(!app.system_state.polling_active);
        // Any late in-flight tick does NOT sample or re-enable polling!
        let _ = app.update(Message::SystemMonitorTick);
        assert_eq!(app.system_monitor.sample_count(), samples_after_open);
        assert!(!app.system_state.polling_active);
        assert!(!app.system_poll_scheduled);
    }

    #[test]
    fn update_restart_guard_preserves_dirty_edits_and_browser_is_fully_removed() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("notes.txt");
        fs::write(&file, "hello\n").unwrap();
        let mut launch = Launch::local().unwrap();
        launch.cwd = dir.path().to_path_buf();
        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: vec![file.clone()],
            close_on_exit: false,
            max_active_override: Some(8),
            config_path: dir.path().join("config.json5"),
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: true,
        });
        let win = app.workspace.window_ids()[0];
        let did = *app.editors.keys().next().unwrap();

        // 1. Check for updates opens About overlay with clean up-to-date status.
        let _ = app.execute_command(win, Command::CheckUpdates);
        assert_eq!(app.windows_ui[&win].help_overlay, Some(HelpOverlay::About));
        assert!(
            app.update_ui
                .status
                .as_deref()
                .unwrap_or("")
                .contains("stable")
        );

        // 2. Dirty editor blocks controlled update restart; cancelling preserves unsaved edits!
        app.editors
            .get_mut(&did)
            .unwrap()
            .doc
            .insert_text("unsaved ");
        assert!(app.editors[&did].doc.is_dirty());
        let _ = app.update(Message::RequestUpdateRestart(win));
        assert!(app.update_ui.restart_blocked_dirty);
        let _ = app.update(Message::CancelUpdateRestart(win));
        assert!(!app.update_ui.restart_blocked_dirty);
        assert_eq!(app.editors[&did].doc.to_text(), "unsaved hello\n");

        // 3. Browser-removal check: zero embedded browser panels, commands, or F12 bindings.
        for panel in vet_storage::ALL_SIDEBAR_PANELS {
            assert!(!panel.to_ascii_lowercase().contains("browser"));
        }
        for spec in vet_core::COMMAND_SPECS {
            let id_l = spec.id.to_ascii_lowercase();
            let lbl_l = spec.label.to_ascii_lowercase();
            assert!(!id_l.contains("browser") && !id_l.contains("devtools"));
            assert!(!lbl_l.contains("browser") && !lbl_l.contains("devtools"));
        }
        assert!(Command::from_action_id("browser:new").is_none());
        assert!(Command::from_action_id("browser:devtools").is_none());
        let f12 = KeyStroke::new(false, false, false, "f12");
        assert!(
            app.keymap
                .resolve(&f12, Some(FocusContext::Terminal))
                .is_none()
        );
        assert!(
            app.keymap
                .resolve(&f12, Some(FocusContext::Editor))
                .is_none()
        );
    }

    #[test]
    fn hotkey_tab_switching_and_sidebar_keyboard_focus_navigation() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("pane.txt");
        fs::write(&file, "init\n").unwrap();
        let mut launch = Launch::local().unwrap();
        launch.cwd = dir.path().to_path_buf();
        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: vec![file],
            close_on_exit: false,
            max_active_override: Some(8),
            config_path: dir.path().join("config.json5"),
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: true,
        });
        let win = app.workspace.window_ids()[0];
        let did = *app.editors.keys().next().unwrap();

        let _ = app.update(Message::NewTab(win));
        let _ = app.update(Message::NewTab(win));
        let tabs: Vec<TabId> = app
            .workspace
            .window(win)
            .unwrap()
            .tabs
            .iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(tabs.len(), 3);
        let (t1, t2, t3) = (tabs[0], tabs[1], tabs[2]);
        assert_eq!(app.workspace.window(win).unwrap().active_tab, Some(t3));

        // 1. Ctrl+Tab wraps forward t3 -> t1 -> t2, updating active_tab AND focused pane!
        let _ = app.handle_key(
            win,
            key_ev(
                Key::Named(Named::Tab),
                Physical::Code(Code::Tab),
                Modifiers::CTRL,
                None,
            ),
        );
        assert_eq!(app.workspace.window(win).unwrap().active_tab, Some(t1));
        assert_eq!(
            app.focused_pane(win).map(|p| p.kind),
            Some(PaneKind::Editor(did))
        );

        let _ = app.handle_key(
            win,
            key_ev(
                Key::Named(Named::Tab),
                Physical::Code(Code::Tab),
                Modifiers::CTRL,
                None,
            ),
        );
        assert_eq!(app.workspace.window(win).unwrap().active_tab, Some(t2));
        assert!(matches!(
            app.focused_pane(win).map(|p| p.kind),
            Some(PaneKind::Terminal(_))
        ));

        // 2. Ctrl+Shift+Tab cycles backward even if X11/Wayland sends Key::Unidentified (ISO_Left_Tab) with Code::Tab.
        let _ = app.handle_key(
            win,
            key_ev(
                Key::Unidentified,
                Physical::Code(Code::Tab),
                Modifiers::CTRL | Modifiers::SHIFT,
                None,
            ),
        );
        assert_eq!(app.workspace.window(win).unwrap().active_tab, Some(t1));

        // 3. Ctrl+PageDown / Ctrl+PageUp and Ctrl+1..3 also switch tabs cleanly.
        let _ = app.handle_key(
            win,
            key_ev(
                Key::Named(Named::PageDown),
                Physical::Code(Code::PageDown),
                Modifiers::CTRL,
                None,
            ),
        );
        assert_eq!(app.workspace.window(win).unwrap().active_tab, Some(t2));
        let _ = app.handle_key(
            win,
            key_ev(
                Key::Character("1".into()),
                Physical::Code(Code::Digit1),
                Modifiers::CTRL,
                None,
            ),
        );
        assert_eq!(app.workspace.window(win).unwrap().active_tab, Some(t1));

        // 4. Opening sidebar via Ctrl+B transfers focus to the sidebar; arrow keys cycle panels without leaking to editor.
        assert!(!app.settings_store.current().sidebar_open);
        assert!(!app.windows_ui[&win].sidebar_focused);
        let _ = app.handle_key(
            win,
            key_ev(
                Key::Character("b".into()),
                Physical::Code(Code::KeyB),
                Modifiers::CTRL,
                None,
            ),
        );
        assert!(app.settings_store.current().sidebar_open);
        assert!(app.windows_ui[&win].sidebar_focused);
        assert_eq!(app.windows_ui[&win].sidebar_panel, "workspace");

        // Typing a letter while sidebar is focused must NOT leak into the editor pane!
        let _ = app.handle_key(
            win,
            key_ev(
                Key::Character("x".into()),
                Physical::Code(Code::KeyX),
                Modifiers::empty(),
                Some("x"),
            ),
        );
        assert_eq!(app.editors[&did].doc.to_text(), "init\n");

        // ArrowDown steps workspace -> search -> git; ArrowUp steps back and wraps to history!
        let _ = app.handle_key(
            win,
            key_ev(
                Key::Named(Named::ArrowDown),
                Physical::Code(Code::ArrowDown),
                Modifiers::empty(),
                None,
            ),
        );
        assert_eq!(app.windows_ui[&win].sidebar_panel, "search");
        let _ = app.handle_key(
            win,
            key_ev(
                Key::Named(Named::ArrowRight),
                Physical::Code(Code::ArrowRight),
                Modifiers::empty(),
                None,
            ),
        );
        assert_eq!(app.windows_ui[&win].sidebar_panel, "git");
        let _ = app.handle_key(
            win,
            key_ev(
                Key::Named(Named::ArrowUp),
                Physical::Code(Code::ArrowUp),
                Modifiers::empty(),
                None,
            ),
        );
        assert_eq!(app.windows_ui[&win].sidebar_panel, "search");
        let _ = app.handle_key(
            win,
            key_ev(
                Key::Named(Named::ArrowLeft),
                Physical::Code(Code::ArrowLeft),
                Modifiers::empty(),
                None,
            ),
        );
        assert_eq!(app.windows_ui[&win].sidebar_panel, "workspace");
        let _ = app.handle_key(
            win,
            key_ev(
                Key::Named(Named::ArrowUp),
                Physical::Code(Code::ArrowUp),
                Modifiers::empty(),
                None,
            ),
        );
        assert_eq!(app.windows_ui[&win].sidebar_panel, "history");

        // 5. Closing sidebar via Ctrl+B restores focus to the active pane immediately!
        let _ = app.handle_key(
            win,
            key_ev(
                Key::Character("b".into()),
                Physical::Code(Code::KeyB),
                Modifiers::CTRL,
                None,
            ),
        );
        assert!(!app.settings_store.current().sidebar_open);
        assert!(!app.windows_ui[&win].sidebar_focused);
        let _ = app.handle_key(
            win,
            key_ev(
                Key::Character("z".into()),
                Physical::Code(Code::KeyZ),
                Modifiers::empty(),
                Some("z"),
            ),
        );
        assert_eq!(app.editors[&did].doc.to_text(), "zinit\n");

        // 6. Escape while sidebar-focused returns focus to the pane while keeping sidebar open.
        let _ = app.update(Message::ToggleSidebar);
        assert!(app.windows_ui[&win].sidebar_focused);
        let _ = app.handle_key(
            win,
            key_ev(
                Key::Named(Named::Escape),
                Physical::Code(Code::Escape),
                Modifiers::empty(),
                None,
            ),
        );
        assert!(app.settings_store.current().sidebar_open);
        assert!(!app.windows_ui[&win].sidebar_focused);
    }

    #[test]
    fn detach_guard_reattach_rename_and_drag_reorder_for_tabs_and_sidebar() {
        let dir = tempfile::tempdir().unwrap();
        let mut launch = Launch::local().unwrap();
        launch.cwd = dir.path().to_path_buf();
        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: Vec::new(),
            close_on_exit: false,
            max_active_override: Some(8),
            config_path: dir.path().join("config.json5"),
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: true,
        });
        let w1 = app.workspace.window_ids()[0];
        let t1 = app.workspace.window(w1).unwrap().tabs[0].id;

        // 1. Detaching the ONLY tab in a window is rejected (prevents infinite detaching).
        let _ = app.execute_command(w1, Command::DetachTab);
        assert_eq!(app.workspace.window_count(), 1);
        assert!(
            app.windows_ui[&w1]
                .notice
                .as_deref()
                .unwrap_or("")
                .contains("Cannot detach")
        );

        // Open a 2nd and 3rd tab; detaching tab 3 succeeds into w2.
        let _ = app.update(Message::NewTab(w1));
        let _ = app.update(Message::NewTab(w1));
        let tabs: Vec<TabId> = app
            .workspace
            .window(w1)
            .unwrap()
            .tabs
            .iter()
            .map(|t| t.id)
            .collect();
        let (t2, t3) = (tabs[1], tabs[2]);
        let _ = app.update(Message::Detach {
            window: w1,
            scope: TransferScope::Tab(t3),
            staged: false,
        });
        assert_eq!(app.workspace.window_count(), 2);
        let w2 = app
            .workspace
            .window_ids()
            .into_iter()
            .find(|&id| id != w1)
            .unwrap();
        let xfer_id = app.workspace.pending_transfers().next().unwrap().id;
        let _ = app.update(Message::CommitTransfer(xfer_id));
        assert_eq!(app.workspace.window(w1).unwrap().tabs.len(), 2);
        assert_eq!(app.workspace.window(w2).unwrap().tabs.len(), 1);
        assert_eq!(app.windows_ui[&w2].detached_from, Some(w1));

        // 2. Detaching again from the single-tab detached window w2 is blocked!
        let _ = app.execute_command(w2, Command::DetachTab);
        assert_eq!(app.workspace.window_count(), 2);
        assert!(
            app.windows_ui[&w2]
                .notice
                .as_deref()
                .unwrap_or("")
                .contains("reattach")
        );

        // 3. Reattaching w2 returns t3 back to w1 and closes w2 cleanly!
        let _ = app.execute_command(w2, Command::ReattachTab);
        assert_eq!(app.workspace.window_count(), 1);
        assert_eq!(app.workspace.window(w1).unwrap().tabs.len(), 3);
        assert_eq!(app.workspace.window(w1).unwrap().active_tab, Some(t3));

        // 4. Inline tab rename: start, type, Enter commits; Escape cancels; blank resets to auto.
        let _ = app.update(Message::StartRenameTab(w1, t1));
        assert!(app.windows_ui[&w1].renaming_tab.is_some());
        // Pre-selected draft is replaced on first typed text.
        let _ = app.handle_key(
            w1,
            key_ev(
                Key::Character("A".into()),
                Physical::Code(Code::KeyA),
                Modifiers::empty(),
                Some("API"),
            ),
        );
        let _ = app.handle_key(
            w1,
            key_ev(
                Key::Named(Named::Enter),
                Physical::Code(Code::Enter),
                Modifiers::empty(),
                None,
            ),
        );
        assert!(app.windows_ui[&w1].renaming_tab.is_none());
        assert_eq!(
            app.workspace
                .window(w1)
                .unwrap()
                .tab(t1)
                .unwrap()
                .label
                .as_deref(),
            Some("API")
        );

        // Escape leaves existing label untouched.
        let _ = app.update(Message::StartRenameTab(w1, t1));
        let _ = app.handle_key(
            w1,
            key_ev(
                Key::Character("X".into()),
                Physical::Code(Code::KeyX),
                Modifiers::empty(),
                Some("Nope"),
            ),
        );
        let _ = app.handle_key(
            w1,
            key_ev(
                Key::Named(Named::Escape),
                Physical::Code(Code::Escape),
                Modifiers::empty(),
                None,
            ),
        );
        assert_eq!(
            app.workspace
                .window(w1)
                .unwrap()
                .tab(t1)
                .unwrap()
                .label
                .as_deref(),
            Some("API")
        );

        // 5. Drag-and-drop reorder tabs: drag t1 (index 0) onto index 2 -> [t2, t3, t1].
        let _ = app.update(Message::TabDragPress(w1, t1, Point::new(40.0, 50.0)));
        let _ = app.update(Message::TabDragHover(w1, 2, Point::new(300.0, 50.0)));
        let _ = app.update(Message::TabDragEnd(w1));
        let order: Vec<TabId> = app
            .workspace
            .window(w1)
            .unwrap()
            .tabs
            .iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(order, vec![t2, t3, t1]);

        // 6. Drag-and-drop reorder sidebar panels (including with a disabled panel skipped cleanly).
        app.persist_settings_mutation(|s| {
            s.sidebar_open = true;
            s.disabled_sidebar_panels = vec!["search".to_owned()];
        });
        let _ = app.update(Message::SidebarDragPress(
            w1,
            "workspace".to_owned(),
            Point::new(24.0, 28.0),
        ));
        // Visible panels are ["workspace", "git", "profiles", ...]; visible index 2 is "profiles".
        let _ = app.update(Message::SidebarDragHover(w1, 2, Point::new(24.0, 112.0)));
        let _ = app.update(Message::SidebarDragEnd(w1));
        let sb_order = &app.settings_store.current().sidebar_panels_order;
        let idx_git = sb_order.iter().position(|p| p == "git").unwrap();
        let idx_profiles = sb_order.iter().position(|p| p == "profiles").unwrap();
        let idx_ws = sb_order.iter().position(|p| p == "workspace").unwrap();
        assert!(idx_git < idx_profiles && idx_profiles < idx_ws);
    }

    #[test]
    fn drag_terminal_and_editor_tabs_to_side_or_bottom_creates_split_view() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("split_drag.rs");
        fs::write(&file, "fn dragged_editor() {}\n").unwrap();
        let mut launch = Launch::local().unwrap();
        launch.cwd = dir.path().to_path_buf();
        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: vec![file],
            close_on_exit: false,
            max_active_override: Some(8),
            config_path: dir.path().join("config.json5"),
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: true,
        });
        let w1 = app.workspace.window_ids()[0];
        let did = *app.editors.keys().next().unwrap();
        // Extract the editor pane into its own tab so we have a dedicated editor tab + terminal tabs.
        let ed_pane = app
            .workspace
            .window(w1)
            .unwrap()
            .all_panes()
            .into_iter()
            .find(|p| p.kind == PaneKind::Editor(did))
            .unwrap()
            .id;
        let editor_tab = app.workspace.extract_pane_to_tab(w1, ed_pane).unwrap();
        let term_tab_1 = app.workspace.window(w1).unwrap().tabs[0].id;
        let _ = app.update(Message::NewTab(w1));
        let term_tab_2 = app.workspace.window(w1).unwrap().tabs[2].id;
        let _ = app.update(Message::NewTab(w1));
        let term_tab_3 = app.workspace.window(w1).unwrap().tabs[3].id;
        assert_eq!(app.workspace.window(w1).unwrap().tabs.len(), 4);

        // Simple click (press + release without drag) selects term_tab_1.
        let _ = app.update(Message::TabDragPress(
            w1,
            term_tab_1,
            Point::new(40.0, 50.0),
        ));
        let _ = app.update(Message::TabDragEnd(w1));
        assert_eq!(
            app.workspace.window(w1).unwrap().active_tab,
            Some(term_tab_1)
        );

        // 1. Drag editor_tab onto Right edge of term_tab_1 -> horizontal split [term_1, editor].
        let _ = app.update(Message::TabDragPress(
            w1,
            editor_tab,
            Point::new(160.0, 50.0),
        ));
        // Press alone must keep term_tab_1 active so we can drop onto it!
        assert_eq!(
            app.workspace.window(w1).unwrap().active_tab,
            Some(term_tab_1)
        );
        let _ = app.update(Message::TabDragSplitZone(w1, Some(SplitDropZone::Right)));
        let _ = app.update(Message::TabDragEnd(w1));
        assert_eq!(app.workspace.window(w1).unwrap().tabs.len(), 3);
        let merged = app.workspace.window(w1).unwrap().active_tab().unwrap();
        assert_eq!(merged.id, term_tab_1);
        assert!(merged.root.check_invariants().is_ok());
        assert_eq!(merged.pane_count(), 2);
        assert_eq!(merged.panes()[1].kind, PaneKind::Editor(did));
        assert_eq!(merged.focused, ed_pane);

        // 2. Drag term_tab_2 onto Left edge -> prepends before existing horizontal split!
        let _ = app.update(Message::TabDragPress(
            w1,
            term_tab_2,
            Point::new(160.0, 50.0),
        ));
        let _ = app.update(Message::TabDragSplitZone(w1, Some(SplitDropZone::Left)));
        let _ = app.update(Message::TabDragEnd(w1));
        assert_eq!(app.workspace.window(w1).unwrap().tabs.len(), 2);
        let merged = app.workspace.window(w1).unwrap().active_tab().unwrap();
        assert!(merged.root.check_invariants().is_ok());
        assert_eq!(merged.pane_count(), 3);
        assert_eq!(merged.panes()[2].kind, PaneKind::Editor(did));

        // 3. Drag term_tab_3 onto Bottom edge -> vertical split with term_tab_3 at the bottom!
        let _ = app.update(Message::TabDragPress(
            w1,
            term_tab_3,
            Point::new(160.0, 50.0),
        ));
        let _ = app.update(Message::TabDragSplitZone(w1, Some(SplitDropZone::Bottom)));
        let _ = app.update(Message::TabDragEnd(w1));
        assert_eq!(app.workspace.window(w1).unwrap().tabs.len(), 1);
        let merged = app.workspace.window(w1).unwrap().active_tab().unwrap();
        assert!(merged.root.check_invariants().is_ok());
        assert_eq!(merged.pane_count(), 4);
        assert!(matches!(
            merged.root,
            vet_core::SplitNode::Branch {
                direction: SplitDirection::Vertical,
                ..
            }
        ));

        // 4. Sidebar edge drag-resize clamps to [200, 600], persists on commit, and resets on double-click.
        let _ = app.update(Message::SidebarResizeDelta(90.0));
        assert_eq!(app.sidebar_width_drag, Some(380.0));
        let _ = app.update(Message::SidebarResizeCommit);
        assert!(app.sidebar_width_drag.is_none());
        assert_eq!(app.settings_store.current().sidebar_width, 380);
        let _ = app.update(Message::SidebarResizeDelta(500.0));
        assert_eq!(app.sidebar_width_drag, Some(600.0));
        let _ = app.update(Message::SidebarResizeDelta(-900.0));
        assert_eq!(app.sidebar_width_drag, Some(200.0));
        let _ = app.update(Message::SidebarResizeCommit);
        assert_eq!(app.settings_store.current().sidebar_width, 200);
        let _ = app.update(Message::SidebarResizeReset);
        assert_eq!(app.settings_store.current().sidebar_width, 290);
    }

    #[test]
    fn preview_and_editor_open_modes_route_to_inline_modal_split_tab_and_window() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sample.txt");
        fs::write(&file, "hello preview\n").unwrap();
        let mut launch = Launch::local().unwrap();
        launch.cwd = dir.path().to_path_buf();
        let cfg_path = dir.path().join("config.json5");
        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: Vec::new(),
            close_on_exit: false,
            max_active_override: Some(8),
            config_path: cfg_path.clone(),
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: true,
        });
        let win = app.workspace.window_ids()[0];

        // 1. Capture a clipboard item and open it in Modal, Tab, Split, and New Window modes!
        let _ = app
            .clipboard_store
            .capture("clipboard line 1\nclipboard line 2");
        let clip_id = app.clipboard_store.entries()[0].id.clone();

        let _ = app.update(Message::SetPreviewOpenMode(PreviewOpenMode::Modal));
        assert_eq!(
            app.settings_store.current().preview_mode,
            PreviewOpenMode::Modal
        );
        assert!(
            fs::read_to_string(&cfg_path)
                .unwrap()
                .contains("previewMode: \"modal\"")
        );

        let _ = app.update(Message::PreviewClipboardItem(win, clip_id.clone()));
        assert_eq!(
            app.windows_ui[&win]
                .preview_modal
                .as_ref()
                .map(|m| m.kind.as_str()),
            Some("Clipboard")
        );
        // Promote preview modal to a New Tab.
        let _ = app.update(Message::PromotePreviewModal(win, PreviewOpenMode::Tab));
        assert!(app.windows_ui[&win].preview_modal.is_none());
        assert_eq!(app.workspace.window(win).unwrap().tabs.len(), 2);

        // 2. Workspace file preview respects Split mode -> splits active tab.
        let _ = app.update(Message::SetPreviewOpenMode(PreviewOpenMode::Split));
        let panes_before = app
            .workspace
            .window(win)
            .unwrap()
            .active_tab()
            .unwrap()
            .pane_count();
        let _ = app.update(Message::WorkspacePreviewFile(win, file.clone()));
        assert_eq!(
            app.workspace
                .window(win)
                .unwrap()
                .active_tab()
                .unwrap()
                .pane_count(),
            panes_before + 1
        );

        // 3. History preview respects Tab and Window modes!
        let sess_id = "preview-test-session".to_owned();
        let now = now_epoch_ms();
        app.history_store
            .start_session(sess_id.clone(), "Bash", "/tmp", "bash", now);
        app.history_store
            .append_chunk(sess_id.clone(), now, "echo hi\nhi\n".to_owned());
        app.history_store.flush();
        app.refresh_history_list();
        let _ = app.update(Message::SetPreviewOpenMode(PreviewOpenMode::Tab));
        let tabs_before = app.workspace.window(win).unwrap().tabs.len();
        let _ = app.update(Message::ViewHistorySession(win, sess_id.clone()));
        assert_eq!(
            app.workspace.window(win).unwrap().tabs.len(),
            tabs_before + 1
        );

        let _ = app.update(Message::SetPreviewOpenMode(PreviewOpenMode::Window));
        let wins_before = app.workspace.window_count();
        let _ = app.update(Message::ViewHistorySession(win, sess_id));
        assert_eq!(app.workspace.window_count(), wins_before + 1);

        // 4. Editor open mode: Tab, Modal (with promote to Split), and Window!
        let _ = app.update(Message::SetEditorOpenMode(EditorOpenMode::Tab));
        assert!(
            fs::read_to_string(&cfg_path)
                .unwrap()
                .contains("editorMode: \"tab\"")
        );
        let tabs_before = app.workspace.window(win).unwrap().tabs.len();
        let _ = app
            .open_file_in_window(win, file.to_str().unwrap())
            .unwrap();
        assert_eq!(
            app.workspace.window(win).unwrap().tabs.len(),
            tabs_before + 1
        );

        let _ = app.update(Message::SetEditorOpenMode(EditorOpenMode::Modal));
        let (modal_did, _) = app
            .open_file_in_window(win, file.to_str().unwrap())
            .unwrap();
        assert_eq!(app.windows_ui[&win].modal_editor, Some(modal_did));
        let _ = app.update(Message::PromoteModalEditor(win, EditorOpenMode::Tab));
        assert!(app.windows_ui[&win].modal_editor.is_none());
        assert!(app.workspace.is_document_owner(win, modal_did));

        let _ = app.update(Message::SetEditorOpenMode(EditorOpenMode::Window));
        let wins_before = app.workspace.window_count();
        let _ = app
            .open_file_in_window(win, file.to_str().unwrap())
            .unwrap();
        assert_eq!(app.workspace.window_count(), wins_before + 1);
    }

    #[test]
    fn context_menus_switch_tab_position_sidebar_side_split_and_close_on_escape() {
        let dir = tempfile::tempdir().unwrap();
        let mut launch = Launch::local().unwrap();
        launch.cwd = dir.path().to_path_buf();
        let cfg_path = dir.path().join("config.json5");
        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: Vec::new(),
            close_on_exit: false,
            max_active_override: Some(8),
            config_path: cfg_path.clone(),
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: true,
        });
        let win = app.workspace.window_ids()[0];
        let tab = app.workspace.window(win).unwrap().tabs[0].id;
        let pane = app
            .workspace
            .window(win)
            .unwrap()
            .active_tab()
            .unwrap()
            .focused_pane()
            .unwrap();
        let PaneKind::Terminal(sid) = pane.kind else {
            panic!("expected terminal pane");
        };

        // 1. Right-click empty tab bar -> switch tab bar position Top -> Left -> Right
        let _ = app.update(Message::OpenContextMenu(
            win,
            Point::new(220.0, 48.0),
            ContextMenuKind::TabBar { tab: None },
        ));
        assert!(app.windows_ui[&win].context_menu.is_some());
        let _ = app.update(Message::ContextMenuAction(
            win,
            Box::new(Message::SetTabBarPosition(TabBarPosition::Left)),
        ));
        assert!(app.windows_ui[&win].context_menu.is_none());
        assert_eq!(
            app.settings_store.current().tab_bar_position,
            TabBarPosition::Left
        );

        // 2. Right-click tab -> Rename Tab closes menu and opens inline rename
        let _ = app.update(Message::OpenContextMenu(
            win,
            Point::new(80.0, 50.0),
            ContextMenuKind::TabBar { tab: Some(tab) },
        ));
        let _ = app.update(Message::ContextMenuAction(
            win,
            Box::new(Message::StartRenameTab(win, tab)),
        ));
        assert!(app.windows_ui[&win].context_menu.is_none());
        assert!(app.windows_ui[&win].renaming_tab.is_some());

        // 3. Right-click sidebar -> move sidebar to Left
        let _ = app.update(Message::OpenContextMenu(
            win,
            Point::new(900.0, 60.0),
            ContextMenuKind::Sidebar,
        ));
        let _ = app.update(Message::ContextMenuAction(
            win,
            Box::new(Message::SetSidebarPlacement(SidebarPlacement::Left)),
        ));
        assert_eq!(
            app.settings_store.current().sidebar_placement,
            SidebarPlacement::Left
        );

        // 4. Right-click terminal -> Escape dismisses menu cleanly
        let _ = app.update(Message::OpenContextMenu(
            win,
            Point::new(300.0, 260.0),
            ContextMenuKind::Terminal {
                pane: pane.id,
                session: sid,
            },
        ));
        assert!(app.windows_ui[&win].context_menu.is_some());
        let _ = app.update(Message::GlobalEscape);
        assert!(app.windows_ui[&win].context_menu.is_none());
    }

    #[test]
    fn workspace_folders_sync_with_active_terminal_tabs_and_split_panes() {
        let dir = tempdir().unwrap();
        let dir_a = dir.path().join("alpha");
        let dir_b = dir.path().join("beta");
        let dir_c = dir.path().join("gamma");
        fs::create_dir_all(&dir_a).unwrap();
        fs::create_dir_all(&dir_b).unwrap();
        fs::create_dir_all(&dir_c).unwrap();
        fs::write(dir_a.join("a.txt"), "a").unwrap();
        fs::write(dir_b.join("b.txt"), "b").unwrap();
        fs::write(dir_c.join("c.txt"), "c").unwrap();
        let canon_a = fs::canonicalize(&dir_a).unwrap();
        let canon_b = fs::canonicalize(&dir_b).unwrap();
        let canon_c = fs::canonicalize(&dir_c).unwrap();

        let mut launch = Launch::local().unwrap();
        launch.cwd = dir_a.clone();
        let (mut app, _) = App::boot(BootConfig {
            launch,
            edit_paths: vec![],
            close_on_exit: false,
            max_active_override: Some(8),
            config_path: dir.path().join("config.json5"),
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: false,
        });
        let win = app.workspace.window_ids()[0];
        let tab1 = app.workspace.window(win).unwrap().tabs[0].id;

        // Open tab 2 pointing at dir_b.
        let _ = app.update(Message::NewTab(win));
        let tab2 = app.workspace.window(win).unwrap().active_tab.unwrap();
        let sid2 = app.active_tab_terminal_id(win).unwrap();
        app.terminals.get_mut(&sid2).unwrap().launch.cwd = dir_b.clone();

        // Switching tabs navigates the workspace browser to each tab's terminal directory.
        let _ = app.update(Message::SelectTab(win, tab1));
        assert_eq!(app.windows_ui[&win].browser.current, canon_a);
        assert!(
            app.windows_ui[&win]
                .browser
                .entries
                .iter()
                .any(|e| e.name == "a.txt")
        );

        let _ = app.update(Message::SelectTab(win, tab2));
        assert_eq!(app.windows_ui[&win].browser.current, canon_b);
        assert!(
            app.windows_ui[&win]
                .browser
                .entries
                .iter()
                .any(|e| e.name == "b.txt")
        );

        // Opening a standalone editor tab does not snap workspace back to tab 1.
        let file_b = dir_b.join("b.txt").to_string_lossy().into_owned();
        let _ = app.update(Message::OpenWorkspaceFile(win, file_b));
        assert_eq!(app.windows_ui[&win].browser.current, canon_b);

        // Split tab 2 with another terminal in dir_c and verify FocusPane + cycle_focus sync.
        let _ = app.update(Message::SelectTab(win, tab2));
        let pane_b = app.focused_pane(win).unwrap().id;
        let _ = app.update(Message::SplitPane {
            window: win,
            target: pane_b,
            direction: SplitDirection::Vertical,
        });
        let pane_c = app.focused_pane(win).unwrap().id;
        let sid_c = app.active_tab_terminal_id(win).unwrap();
        app.terminals.get_mut(&sid_c).unwrap().launch.cwd = dir_c.clone();

        let _ = app.update(Message::FocusPane(win, pane_b));
        assert_eq!(app.windows_ui[&win].browser.current, canon_b);
        let _ = app.update(Message::FocusPane(win, pane_c));
        assert_eq!(app.windows_ui[&win].browser.current, canon_c);
        let _ = app.execute_command(win, Command::FocusNextPane);
        assert_eq!(app.windows_ui[&win].browser.current, canon_b);

        // WorkspaceGoUp can navigate above the initial root directory too.
        let canon_parent = fs::canonicalize(dir.path()).unwrap();
        let _ = app.update(Message::WorkspaceGoUp(win));
        assert_eq!(app.windows_ui[&win].browser.current, canon_parent);
        assert_eq!(app.windows_ui[&win].browser.root, canon_parent);
    }

    #[test]
    fn format_cd_command_and_interactive_shell_detection() {
        let dir = Path::new("/tmp/my 'quoted' dir");
        assert_eq!(
            format_cd_command(OsStr::new("/bin/bash"), dir).as_deref(),
            Some("cd -- '/tmp/my '\\''quoted'\\'' dir'\r")
        );
        assert_eq!(
            format_cd_command(OsStr::new("/usr/bin/fish"), Path::new("/tmp/a\\b'c")).as_deref(),
            Some("cd -- '/tmp/a\\\\b\\'c'\r")
        );
        assert_eq!(
            format_cd_command(OsStr::new("pwsh.exe"), Path::new("C:\\work\\o'reilly [1]"))
                .as_deref(),
            Some("Set-Location -LiteralPath 'C:\\work\\o''reilly [1]'\r")
        );
        assert_eq!(
            format_cd_command(OsStr::new("cmd.exe"), Path::new("C:\\work\\proj")).as_deref(),
            Some("cd /d \"C:\\work\\proj\"\r")
        );
        assert_eq!(
            format_cd_command(OsStr::new("cmd.exe"), Path::new("C:\\work\\%USERPROFILE%")),
            None
        );
        assert_eq!(
            format_cd_command(OsStr::new("bash"), Path::new("/tmp/bad\nline")),
            None
        );

        let default_prog = OsStr::new("/bin/bash");
        let mut shell_launch = Launch::local().unwrap();
        shell_launch.program = "/bin/zsh".into();
        shell_launch.args.clear();
        assert!(is_interactive_local_shell(&shell_launch, default_prog));

        let mut ssh_launch = shell_launch.clone();
        ssh_launch.program = "ssh".into();
        assert!(!is_interactive_local_shell(&ssh_launch, default_prog));

        let mut docker_launch = shell_launch.clone();
        docker_launch.program = "docker".into();
        assert!(!is_interactive_local_shell(&docker_launch, default_prog));

        let mut oneshot = shell_launch.clone();
        oneshot.args = vec!["-c".into(), "echo hi".into()];
        assert!(!is_interactive_local_shell(&oneshot, default_prog));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn workspace_and_active_terminal_navigate_both_ways_with_live_pty() {
        let dir = tempdir().unwrap();
        let proj = dir.path().join("proj");
        let sub = proj.join("sub");
        fs::create_dir_all(&sub).unwrap();
        let canon_dir = fs::canonicalize(dir.path()).unwrap();
        let canon_proj = fs::canonicalize(&proj).unwrap();
        let canon_sub = fs::canonicalize(&sub).unwrap();

        let mut launch = Launch::local().unwrap();
        launch.program = "/bin/sh".into();
        launch.args = vec![];
        launch.cwd = proj.clone();
        let (mut app, _) = App::boot(BootConfig {
            launch: launch.clone(),
            edit_paths: vec![],
            close_on_exit: false,
            max_active_override: Some(8),
            config_path: dir.path().join("config.json5"),
            data_path: dir.path().join("data"),
            state_path: dir.path().join("state"),
            has_cli_override: false,
        });
        let win = app.workspace.window_ids()[0];
        let sid = app.active_tab_terminal_id(win).unwrap();
        let session = Session::spawn(&launch, Size::new(80, 24, 9, 20)).unwrap();
        let pid = session.pid().expect("spawned /bin/sh has pid");
        {
            let term = app.terminals.get_mut(&sid).unwrap();
            term.session = Some(session);
            term.started = true;
        }
        let _ = app.update(Message::WorkspaceFollowCwd(win));
        assert_eq!(app.windows_ui[&win].browser.current, canon_proj);

        let wait_proc_cwd = |expected: &Path| -> bool {
            for _ in 0..80 {
                if let Ok(cur) = fs::read_link(format!("/proc/{pid}/cwd"))
                    && fs::canonicalize(&cur).unwrap_or(cur) == expected
                {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            false
        };

        // 1. Workspace -> Terminal: entering `sub` updates workspace and cd's the live shell.
        let _ = app.update(Message::WorkspaceEnterDir(win, sub.clone()));
        assert_eq!(app.windows_ui[&win].browser.current, canon_sub);
        assert!(
            wait_proc_cwd(&canon_sub),
            "expected live shell to cd into {}",
            canon_sub.display()
        );

        // 2. Workspace -> Terminal: going Up twice (proj, then parent dir above root) cd's shell.
        let _ = app.update(Message::WorkspaceGoUp(win));
        assert_eq!(app.windows_ui[&win].browser.current, canon_proj);
        assert!(wait_proc_cwd(&canon_proj));

        let _ = app.update(Message::WorkspaceGoUp(win));
        assert_eq!(app.windows_ui[&win].browser.current, canon_dir);
        assert!(wait_proc_cwd(&canon_dir));

        // 3. Alt-screen guard: while terminal is in alt-screen, Workspace navigates without cd'ing.
        app.terminals
            .get_mut(&sid)
            .unwrap()
            .screen
            .feed(b"\x1b[?1049h");
        let _ = app.update(Message::WorkspaceEnterDir(win, proj.clone()));
        assert_eq!(app.windows_ui[&win].browser.current, canon_proj);
        assert_eq!(
            app.windows_ui[&win].notice.as_deref(),
            Some("Opened folder in Workspace · active terminal is busy")
        );
        std::thread::sleep(Duration::from_millis(80));
        let cur = fs::read_link(format!("/proc/{pid}/cwd")).unwrap();
        assert_eq!(fs::canonicalize(&cur).unwrap_or(cur), canon_dir);
        app.terminals
            .get_mut(&sid)
            .unwrap()
            .screen
            .feed(b"\x1b[?1049l");

        // 4. Terminal -> Workspace: running `cd` in the live shell updates Workspace on output.
        app.terminals
            .get_mut(&sid)
            .unwrap()
            .send(format!("cd -- '{}'\r", canon_sub.display()).into_bytes());
        assert!(wait_proc_cwd(&canon_sub));
        app.terminals.get_mut(&sid).unwrap().last_cwd = Some(canon_proj.clone());
        let next_batch = app.terminals[&sid].session.as_ref().unwrap().next_batch();
        let batch = iced::futures::executor::block_on(next_batch);
        let _ = app.update(Message::Received(sid, batch));
        assert_eq!(app.windows_ui[&win].browser.current, canon_sub);
    }

    #[test]
    fn broadcast_osc52_editor_ergonomics_tunnels_and_git_workflows_end_to_end() {
        let (mut app, _dir, file_path, win, _, _) = test_app_with_file();

        // 1. Settings toggles persist cleanly and update live terminals.
        assert!(app.settings_store.current().osc52_copy);
        let _ = app.update(Message::ToggleOsc52Copy);
        assert!(!app.settings_store.current().osc52_copy);
        assert!(
            app.terminals
                .values()
                .all(|t| !t.screen.osc52_copy_enabled())
        );
        let _ = app.update(Message::ToggleOsc52Copy);
        assert!(app.settings_store.current().osc52_copy);

        assert!(!app.settings_store.current().editor_word_wrap);
        let _ = app.execute_command(win, Command::ToggleWordWrap);
        assert!(app.settings_store.current().editor_word_wrap);

        // 2. Broadcast input toggles cleanly per tab.
        assert!(!app.is_tab_broadcasting(win));
        let _ = app.execute_command(win, Command::ToggleBroadcastInput);
        assert!(app.is_tab_broadcasting(win));
        let _ = app.execute_command(win, Command::ToggleBroadcastInput);
        assert!(!app.is_tab_broadcasting(win));

        // 3. Editor Go to Line & multi-cursor AddNextOccurrence + Escape cleanup.
        fs::write(&file_path, "alpha beta\nalpha gamma\nalpha delta\n").unwrap();
        let (did, _) = app
            .open_local_file(win, &file_path)
            .expect("open test file");
        let _ = app.execute_command(win, Command::GoToLine);
        app.edit_bottom_bar(win, BarEdit::Insert("2:3"));
        let bar = std::mem::take(&mut app.windows_ui.get_mut(&win).unwrap().bar);
        let _ = app.submit_bottom_bar(win, bar, false);
        assert_eq!(app.editors[&did].doc.cursor_line_col_1based(), (2, 3));

        // AddNextOccurrence selects `alpha`, then adds the remaining 2 occurrences.
        let _ = app.execute_command(win, Command::AddNextOccurrence);
        let _ = app.execute_command(win, Command::AddNextOccurrence);
        let _ = app.execute_command(win, Command::AddNextOccurrence);
        assert_eq!(app.editors[&did].doc.all_selections().len(), 3);
        // Escape collapses extra cursors without closing the editor.
        let _ = app.handle_editor_key(
            win,
            did,
            Key::Named(Named::Escape),
            Modifiers::empty(),
            None,
        );
        assert!(!app.editors[&did].doc.has_extra_cursors());

        // 4. SSH Tunnel add & delete through BottomBar prompt and Message handlers.
        let _ = app.update(Message::RemoteAddHostPrompt(win));
        app.edit_bottom_bar(
            win,
            BarEdit::Insert("TunnelBox | ops@10.0.0.5:2222 | agent"),
        );
        let bar = std::mem::take(&mut app.windows_ui.get_mut(&win).unwrap().bar);
        let _ = app.submit_bottom_bar(win, bar, false);
        let host_id = app.ssh_host_store.hosts()[0].id.clone();

        let _ = app.update(Message::RemoteAddTunnelPrompt(win, host_id.clone()));
        app.edit_bottom_bar(win, BarEdit::Insert("L 5432:127.0.0.1:5432"));
        let bar = std::mem::take(&mut app.windows_ui.get_mut(&win).unwrap().bar);
        let _ = app.submit_bottom_bar(win, bar, false);
        assert_eq!(app.ssh_host_store.get(&host_id).unwrap().tunnels.len(), 1);
        let tid = app.ssh_host_store.get(&host_id).unwrap().tunnels[0]
            .id
            .clone();
        let _ = app.update(Message::RemoteDeleteTunnel(win, host_id.clone(), tid));
        assert!(app.ssh_host_store.get(&host_id).unwrap().tunnels.is_empty());
    }
}
