use crate::{
    app::Message,
    drag::{DragTile, DropEdge},
    icons::{IconKind, app_icon, icon, icon_themed},
    palette_ui::PaletteMode,
    theme_ui::{to_iced, to_iced_alpha},
    ui_style::{
        accent_pill_btn, backdrop_style, card_style, chip_btn, danger_btn, ghost_btn, kbd_badge,
        list_row_btn, modal_card_style, pill_badge, primary_btn, progress_bar, secondary_btn,
        styled_scroll, styled_tooltip, usage_color,
    },
};
use iced::{
    Element, Fill, Font, Length, Point,
    widget::{
        button, column, container, mouse_area, row, space, text,
        tooltip::Position as TooltipPosition,
    },
};
use std::{collections::BTreeMap, path::PathBuf};
use vet_core::{
    APP_ID, DocumentId, PaneId, SessionId, SplitDirection, TabId, ThemePalette, TransferScope,
    WINDOW_TITLE, WindowId,
};
use vet_platform::{
    DockerAction, DockerContainer, DockerImage, ListeningPort, SystemSnapshot, format_bytes,
    format_rate, format_uptime,
};
use vet_remote::{
    ActiveTunnelInfo, ConflictPolicy, DetectedSshTarget, RemoteDirEntry, RemoteFilePreview,
    SshConfigAlias, SshHost, TrustDecision,
};
use vet_storage::{
    AppSettings, ClipboardEntry, HistorySession, PreviewOpenMode, ScrollbackPage, ShellProfile,
    SidebarPlacement, Snippet, TabBarPosition, WorkspaceSnapshot,
};
use vet_workspace::{
    DiffLineKind, DiscoveredTask, FilePreview, GitBranch, GitCommit, GitDiff, GitStash, GitStatus,
    SearchOutcome, WorkspaceEntry,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpOverlay {
    Welcome,
    About,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextMenuKind {
    TabBar { tab: Option<TabId> },
    Terminal { pane: PaneId, session: SessionId },
    Editor { pane: PaneId, doc: DocumentId },
    Sidebar,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContextMenuState {
    pub pos: Point,
    pub kind: ContextMenuKind,
}

#[derive(Clone, Debug)]
pub struct HistoryViewerState {
    pub session_id: String,
    pub title: String,
    pub page: ScrollbackPage,
}

impl HistoryViewerState {
    pub fn output(&self) -> String {
        let text: String = self.page.chunks.iter().map(|c| c.text.as_str()).collect();
        if text.trim().is_empty() {
            "(no logged output)".to_owned()
        } else {
            text
        }
    }

    pub fn prepend(&mut self, mut older: ScrollbackPage) {
        older.chunks.append(&mut self.page.chunks);
        older.oldest_chunk_id = older.oldest_chunk_id.or(self.page.oldest_chunk_id);
        self.page = older;
    }
}

pub const WORKSPACE_BATCH: usize = 80;

#[derive(Clone, Debug)]
pub struct WorkspaceBrowserState {
    pub root: PathBuf,
    pub current: PathBuf,
    pub rel_dir: String,
    pub entries: Vec<WorkspaceEntry>,
    pub visible_entries: usize,
    pub show_hidden: bool,
    pub truncated: bool,
    pub loaded: bool,
    pub error: Option<String>,
    pub preview: Option<FilePreview>,
}

impl WorkspaceBrowserState {
    pub fn new(root: PathBuf) -> Self {
        Self {
            current: root.clone(),
            root,
            rel_dir: String::new(),
            entries: Vec::new(),
            visible_entries: WORKSPACE_BATCH,
            show_hidden: false,
            truncated: false,
            loaded: false,
            error: None,
            preview: None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct WorkspaceSearchState {
    pub query: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub is_regex: bool,
    pub searching: bool,
    pub seq: u64,
    pub outcome: Option<SearchOutcome>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GitSubTab {
    #[default]
    Changes,
    Graph,
    Branches,
    Stashes,
}

#[derive(Clone, Debug, Default)]
pub struct GitPanelState {
    pub tab: GitSubTab,
    pub status: Option<GitStatus>,
    pub commits: Vec<GitCommit>,
    pub branches: Vec<GitBranch>,
    pub stashes: Vec<GitStash>,
    pub error: Option<String>,
    pub confirm_discard: Option<String>,
    pub diff: Option<GitDiff>,
}

#[derive(Clone, Debug, Default)]
pub struct ScriptsPanelState {
    pub tasks: Vec<DiscoveredTask>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConnectionsTab {
    #[default]
    Hosts,
    Sftp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingConnectAction {
    InteractiveSsh,
    SftpConnect,
}

#[derive(Clone, Debug)]
pub struct PendingHostTrust {
    pub host: SshHost,
    pub alias: Option<String>,
    pub action: PendingConnectAction,
    pub decision: TrustDecision,
}

#[derive(Clone, Debug)]
pub struct ConnectionsPanelState {
    pub tab: ConnectionsTab,
    pub aliases: Vec<SshConfigAlias>,
    pub detected: Vec<DetectedSshTarget>,
    pub pending_trust: Option<PendingHostTrust>,
    pub active_sftp_host: Option<SshHost>,
    pub active_sftp_connection_id: Option<u64>,
    pub sftp_dir: String,
    pub sftp_show_hidden: bool,
    pub sftp_entries: Vec<RemoteDirEntry>,
    pub sftp_preview: Option<RemoteFilePreview>,
    pub sftp_loading: bool,
    pub sftp_transferring: bool,
    pub sftp_transfer_status: Option<String>,
    pub sftp_conflict_policy: ConflictPolicy,
    pub notice: Option<String>,
    pub error: Option<String>,
    pub seq: u64,
}

impl Default for ConnectionsPanelState {
    fn default() -> Self {
        Self {
            tab: ConnectionsTab::Hosts,
            aliases: Vec::new(),
            detected: Vec::new(),
            pending_trust: None,
            active_sftp_host: None,
            active_sftp_connection_id: None,
            sftp_dir: String::new(),
            sftp_show_hidden: false,
            sftp_entries: Vec::new(),
            sftp_preview: None,
            sftp_loading: false,
            sftp_transferring: false,
            sftp_transfer_status: None,
            sftp_conflict_policy: ConflictPolicy::FailIfExists,
            notice: None,
            error: None,
            seq: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DockerSubTab {
    #[default]
    Containers,
    Images,
}

#[derive(Clone, Debug, Default)]
pub struct DockerPanelState {
    pub tab: DockerSubTab,
    pub containers: Vec<DockerContainer>,
    pub images: Vec<DockerImage>,
    pub logs_target: Option<String>,
    pub logs_text: Option<String>,
    pub confirm_remove: Option<String>,
    pub loading: bool,
    pub unavailable: Option<String>,
    pub notice: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct PortsPanelState {
    pub listeners: Vec<ListeningPort>,
    pub confirm_stop: Option<ListeningPort>,
    pub notice: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct SystemPanelState {
    pub snapshot: Option<SystemSnapshot>,
    pub polling_active: bool,
}

pub struct SidebarData<'a> {
    pub browser: &'a WorkspaceBrowserState,
    pub search: &'a WorkspaceSearchState,
    pub git: &'a GitPanelState,
    pub scripts: &'a ScriptsPanelState,
    pub docker: &'a DockerPanelState,
    pub ports: &'a PortsPanelState,
    pub system: &'a SystemPanelState,
    pub ssh_hosts: &'a [SshHost],
    pub ssh_hosts_error: Option<&'a str>,
    pub active_tunnels: &'a [ActiveTunnelInfo],
    pub connections: &'a ConnectionsPanelState,
    pub named_workspaces: &'a BTreeMap<String, WorkspaceSnapshot>,
    pub profiles: &'a [ShellProfile],
    pub profiles_error: Option<&'a str>,
    pub snippets: &'a [Snippet],
    pub clipboard: &'a [ClipboardEntry],
    pub history_sessions: &'a [HistorySession],
    pub history_query: &'a str,
    pub history_logging: bool,
    pub history_error: Option<&'a str>,
    pub history_viewer: Option<&'a HistoryViewerState>,
}

pub fn panel_meta(id: &str) -> (&'static str, &'static str) {
    match id {
        "workspace" => (
            "Workspace",
            "Browse, preview and open local or remote files",
        ),
        "search" => ("Search", "Grouped content search across workspace"),
        "git" => ("Git", "Branch, status, commit, graph and diffs"),
        "profiles" => ("Profiles", "Shell profiles and named workspaces"),
        "scripts" => ("Scripts", "Discovered project tasks"),
        "docker" => ("Docker", "Containers, images, logs and exec"),
        "ports" => ("Ports", "Listening TCP ports and safe stop"),
        "system" => ("System", "CPU, memory, network, disks and sensors"),
        "snippets" => ("Snippets", "Reusable command snippets"),
        "clipboard" => ("Clipboard", "Captured clipboard history"),
        "connections" => ("Connections", "SSH hosts, config aliases and SFTP"),
        "history" => ("History", "SQLite FTS5 terminal history"),
        _ => ("Panel", ""),
    }
}

fn single_line_preview(raw: &str, max_chars: usize) -> String {
    let flat: String = raw
        .chars()
        .map(|c| {
            if c == '\n' || c == '\r' || c == '\t' {
                ' '
            } else {
                c
            }
        })
        .filter(|c| !c.is_control())
        .collect();
    let trimmed = flat.trim();
    if trimmed.chars().count() > max_chars {
        trimmed
            .chars()
            .take(max_chars.saturating_sub(1))
            .collect::<String>()
            + "…"
    } else {
        trimmed.to_owned()
    }
}

pub fn view_title_bar<'a>(
    win: WindowId,
    palette: &'a ThemePalette,
    width: f32,
) -> Element<'a, Message> {
    let p = *palette;
    let compact = width < 640.0;
    let button_width = if compact { 32.0 } else { 40.0 };
    let search_width = if compact {
        (width - 276.0).clamp(106.0, 230.0)
    } else {
        (width - 480.0).clamp(270.0, 340.0)
    };
    let mantle = to_iced(p.mantle());
    let crust = to_iced(p.crust());
    let surface = to_iced(p.surface());
    let border = to_iced(p.border());
    let accent = to_iced(p.accent);
    let fg = to_iced(p.foreground);
    let muted = to_iced(p.muted());
    let close_hover_bg = iced::Color::from_rgb8(0xe6, 0x45, 0x53);

    let icon_btn =
        |kind: IconKind, subtle: bool, is_close: bool, tip: &'static str, msg: Message| {
            let base_color = if subtle { muted } else { fg };
            let btn = button(
                container(icon_themed(kind, 16.0))
                    .width(Fill)
                    .height(Fill)
                    .center(Fill),
            )
            .width(Length::Fixed(button_width))
            .height(Length::Fixed(31.0))
            .padding(0)
            .style(move |_, status| {
                let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: if hovered {
                        Some(if is_close {
                            close_hover_bg.into()
                        } else {
                            surface.into()
                        })
                    } else {
                        None
                    },
                    text_color: if hovered && is_close {
                        iced::Color::WHITE
                    } else if hovered {
                        fg
                    } else {
                        base_color
                    },
                    border: iced::Border::default(),
                    shadow: iced::Shadow::default(),
                    snap: true,
                }
            })
            .on_press(msg);
            styled_tooltip(btn, tip, TooltipPosition::Bottom, p)
        };

    let left_group = container(
        mouse_area(
            container(
                row![
                    app_icon(17.0),
                    text("Vet").size(14).color(fg),
                    space::horizontal(),
                ]
                .spacing(7)
                .align_y(iced::Center),
            )
            .width(Fill)
            .height(Fill)
            .padding([0, 10])
            .align_y(iced::Center),
        )
        .on_press(Message::WindowDrag(win))
        .on_double_click(Message::WindowToggleMaximize(win)),
    )
    .width(Length::FillPortion(1))
    .height(Fill);

    let kbd_hint = container(
        text("Ctrl+Shift+P")
            .font(Font::MONOSPACE)
            .size(10)
            .color(muted)
            .wrapping(iced::advanced::text::Wrapping::None),
    )
    .padding([2, 5])
    .style(move |_| container::Style {
        background: Some(surface.into()),
        border: iced::Border {
            color: to_iced_alpha(p.border(), 0.75),
            width: 1.0,
            radius: 4.0.into(),
        },
        ..Default::default()
    });

    let search_pill = styled_tooltip(
        button(
            container(
                row![
                    icon(IconKind::Search, 14.0, muted),
                    text(if compact {
                        "Search…"
                    } else if width < 800.0 {
                        "Commands & files"
                    } else {
                        "Search commands & files…"
                    })
                    .size(12)
                    .color(muted)
                    .wrapping(iced::advanced::text::Wrapping::None),
                    space::horizontal(),
                    (!compact).then_some(kbd_hint),
                ]
                .spacing(7)
                .align_y(iced::Center),
            )
            .width(Fill)
            .height(Fill)
            .align_y(iced::Center),
        )
        .width(Length::Fixed(search_width))
        .height(Length::Fixed(26.0))
        .padding([0, 8])
        .style(move |_, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(if hovered {
                    surface.into()
                } else {
                    crust.into()
                }),
                text_color: fg,
                border: iced::Border {
                    color: if hovered { accent } else { border },
                    width: 1.0,
                    radius: 6.0.into(),
                },
                shadow: iced::Shadow::default(),
                snap: true,
            }
        })
        .on_press(Message::TogglePalette(win, PaletteMode::Commands)),
        "Command Palette (Ctrl+Shift+P)",
        TooltipPosition::Bottom,
        p,
    );

    let right_drag = mouse_area(container(space::horizontal()).width(Fill).height(Fill))
        .on_press(Message::WindowDrag(win))
        .on_double_click(Message::WindowToggleMaximize(win));

    let right_group = container(
        row![
            right_drag,
            icon_btn(
                IconKind::Workspace,
                true,
                false,
                "Toggle Sidebar (Ctrl+B)",
                Message::ToggleSidebar,
            ),
            icon_btn(
                IconKind::Info,
                true,
                false,
                "About Vet",
                Message::ShowHelpOverlay(win, HelpOverlay::About),
            ),
            icon_btn(
                IconKind::Settings,
                true,
                false,
                "Settings (Ctrl+,)",
                Message::ToggleSettings(win),
            ),
            icon_btn(
                IconKind::Minimize,
                false,
                false,
                "Minimize",
                Message::WindowMinimize(win),
            ),
            icon_btn(
                IconKind::Maximize,
                false,
                false,
                "Maximize / Restore",
                Message::WindowToggleMaximize(win),
            ),
            icon_btn(
                IconKind::Close,
                false,
                true,
                "Close Window",
                Message::WindowCloseButton(win),
            ),
        ]
        .align_y(iced::Center),
    )
    .width(if width < 750.0 {
        Length::Fixed(button_width * 6.0)
    } else {
        Length::Fill
    })
    .height(Fill);

    let bar = container(row![left_group, search_pill, right_group].align_y(iced::Center))
        .width(Fill)
        .height(Length::Fixed(31.0))
        .style(move |_| container::Style {
            background: Some(mantle.into()),
            ..Default::default()
        });

    let bottom_seam = container(space::horizontal())
        .width(Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(border.into()),
            ..Default::default()
        });

    column![bar, bottom_seam].width(Fill).into()
}

#[derive(Clone, Copy, Debug)]
pub struct SidebarDragView<'a> {
    pub panel_id: &'a str,
    pub start_pos: Point,
    pub active: bool,
    pub target_index: Option<usize>,
}

pub fn view_detached_bar<'a>(win: WindowId, palette: &'a ThemePalette) -> Element<'a, Message> {
    let mantle = to_iced(palette.mantle());
    let border = to_iced(palette.border());
    let fg = to_iced(palette.foreground);
    let muted = to_iced(palette.muted());
    let accent = to_iced(palette.accent);
    let surface = to_iced(palette.surface());

    let reattach_btn = button(text("reattach").size(12))
        .padding([3, 10])
        .style(move |_, status| button::Style {
            background: if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                Some(surface.into())
            } else {
                None
            },
            text_color: if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                fg
            } else {
                accent
            },
            border: iced::Border {
                radius: 4.0.into(),
                ..Default::default()
            },
            shadow: iced::Shadow::default(),
            snap: true,
        })
        .on_press(Message::ReattachTab(win));

    let strip = container(
        row![
            text("detached").size(12).color(muted),
            space::horizontal(),
            reattach_btn,
        ]
        .align_y(iced::Center),
    )
    .width(Fill)
    .height(Length::Fixed(27.0))
    .padding([0, 12])
    .center_y(27)
    .style(move |_| container::Style {
        background: Some(mantle.into()),
        ..Default::default()
    });

    let divider = container(space::horizontal())
        .width(Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(border.into()),
            ..Default::default()
        });

    column![strip, divider].width(Fill).into()
}

#[allow(clippy::too_many_arguments)]
pub fn view_sidebar<'a>(
    win: WindowId,
    settings: &'a AppSettings,
    palette: &'a ThemePalette,
    active_panel: &'a str,
    sidebar_focused: bool,
    sidebar_width: f32,
    sidebar_drag: Option<SidebarDragView<'a>>,
    data: &SidebarData<'a>,
) -> Element<'a, Message> {
    let p = *palette;
    let mantle = to_iced(p.mantle());
    let crust = to_iced(p.crust());
    let surface = to_iced(p.surface());
    let border = to_iced(p.border());
    let accent = to_iced(p.accent);
    let fg = to_iced(p.foreground);
    let muted = to_iced(p.muted());
    let green = to_iced(p.ansi[2]);
    let warn = to_iced(p.ansi[3]);
    let red = to_iced(p.ansi[1]);

    let visible_panels: Vec<&str> = settings
        .sidebar_panels_order
        .iter()
        .map(String::as_str)
        .filter(|id| !settings.disabled_sidebar_panels.iter().any(|d| d == id))
        .collect();

    let (title, subtitle) = panel_meta(active_panel);
    let place_icon = match settings.sidebar_placement {
        SidebarPlacement::Left => "→",
        SidebarPlacement::Right => "←",
    };
    let place_tip = match settings.sidebar_placement {
        SidebarPlacement::Left => "Move sidebar to right",
        SidebarPlacement::Right => "Move sidebar to left",
    };
    let active_pos = visible_panels
        .iter()
        .position(|panel| *panel == active_panel);
    let can_up = active_pos.is_some_and(|i| i > 0);
    let can_down = active_pos.is_some_and(|i| i + 1 < visible_panels.len());

    let mut header_row = row![
        (sidebar_width >= 255.0).then(|| icon(IconKind::for_panel(active_panel), 16.0, accent)),
        container(
            text(title)
                .size(13)
                .color(fg)
                .wrapping(iced::advanced::text::Wrapping::None)
        )
        .width(Fill)
        .clip(true),
    ]
    .spacing(2)
    .align_y(iced::Center);
    if can_up && sidebar_width >= 250.0 {
        header_row = header_row.push(styled_tooltip(
            button(text("↑").size(13))
                .style(ghost_btn(p))
                .padding([4, 6])
                .on_press(Message::MoveSidebarPanel(active_panel.to_owned(), -1)),
            "Move panel up",
            TooltipPosition::Bottom,
            p,
        ));
    }
    if can_down && sidebar_width >= 250.0 {
        header_row = header_row.push(styled_tooltip(
            button(text("↓").size(13))
                .style(ghost_btn(p))
                .padding([4, 6])
                .on_press(Message::MoveSidebarPanel(active_panel.to_owned(), 1)),
            "Move panel down",
            TooltipPosition::Bottom,
            p,
        ));
    }
    header_row = header_row
        .push(styled_tooltip(
            button(text(place_icon).size(14))
                .style(ghost_btn(p))
                .padding([4, 6])
                .on_press(Message::ToggleSidebarPlacement),
            place_tip,
            TooltipPosition::Bottom,
            p,
        ))
        .push(styled_tooltip(
            button(text("×").size(13))
                .style(ghost_btn(p))
                .padding([4, 6])
                .on_press(Message::ToggleSidebar),
            "Close sidebar (Ctrl+B)",
            TooltipPosition::Bottom,
            p,
        ));

    let header = mouse_area(
        container(header_row)
            .width(Fill)
            .height(Length::Fixed(34.0))
            .padding([0, 10])
            .center_y(34)
            .style(move |_| container::Style {
                background: Some(mantle.into()),
                ..Default::default()
            }),
    )
    .on_right_press(Message::OpenContextMenuAtCursor(
        win,
        ContextMenuKind::Sidebar,
    ));

    // Vertical 48px icon rail (`36x36`, `8px` radius) with pointer drag-and-drop reordering,
    // soft translucent accent active highlight, and themed tooltips on every panel icon.
    let drag_from_idx =
        sidebar_drag.and_then(|d| visible_panels.iter().position(|panel| *panel == d.panel_id));
    let tip_pos = match settings.sidebar_placement {
        SidebarPlacement::Left => TooltipPosition::Right,
        SidebarPlacement::Right => TooltipPosition::Left,
    };
    let mut rail = column![].spacing(6).padding([12, 6]).align_x(iced::Center);
    for (idx, id) in visible_panels.iter().enumerate() {
        let selected = *id == active_panel;
        let id_owned = (*id).to_owned();
        let (panel_label, _) = panel_meta(id);
        let glyph_color = if selected { accent } else { muted };
        let is_source = sidebar_drag.is_some_and(|d| d.panel_id == *id);
        let is_active_drag = sidebar_drag.is_some_and(|d| d.active);
        let tile_border = iced::Border {
            color: if selected {
                to_iced_alpha(p.accent, if sidebar_focused { 0.95 } else { 0.50 })
            } else {
                iced::Color::TRANSPARENT
            },
            width: if selected {
                if sidebar_focused { 2.0 } else { 1.0 }
            } else {
                0.0
            },
            radius: 8.0.into(),
        };
        let drop_indicator = if let Some(d) = sidebar_drag
            && d.active
            && d.target_index == Some(idx)
            && drag_from_idx.is_some_and(|from| from != idx)
        {
            let edge = if drag_from_idx.is_some_and(|from| from < idx) {
                DropEdge::Bottom
            } else {
                DropEdge::Top
            };
            Some((edge, accent))
        } else {
            None
        };
        let tile_bg = if selected {
            Some(to_iced_alpha(p.accent, 0.16))
        } else {
            None
        };
        let tile_inner = container(icon(IconKind::for_panel(id), 17.0, glyph_color))
            .width(Length::Fixed(36.0))
            .height(Length::Fixed(36.0))
            .center(Fill)
            .style(move |_| container::Style {
                background: tile_bg.map(Into::into),
                border: tile_border,
                ..Default::default()
            });
        let icon_tile: Element<'_, Message> = DragTile::new(tile_inner)
            .width(Length::Fixed(36.0))
            .height(Length::Fixed(36.0))
            .border(tile_border)
            .hover_bg((!selected).then_some(surface))
            .on_press(move |pos| Message::SidebarDragPress(win, id_owned.clone(), pos))
            .on_right_press(move |pos| Message::OpenContextMenu(win, pos, ContextMenuKind::Sidebar))
            .drag_context(
                sidebar_drag.map(|d| d.start_pos),
                is_source,
                move |pos| Message::SidebarDragHover(win, idx, pos),
                Message::SidebarDragEnd(win),
            )
            .dimmed((is_source && is_active_drag).then_some(iced::Color { a: 0.45, ..crust }))
            .drop_indicator(drop_indicator)
            .into();
        rail = rail.push(styled_tooltip(icon_tile, panel_label, tip_pos, p));
    }

    let icon_rail = container(styled_scroll(rail, p).height(Fill))
        .width(Length::Fixed(48.0))
        .height(Fill)
        .style(move |_| container::Style {
            background: Some(crust.into()),
            ..Default::default()
        });

    // Active panel body
    let panel_body: Element<'_, Message> = match active_panel {
        "workspace" => {
            let b = data.browser;
            let compact = sidebar_width < 265.0;
            let mut nav = row![].spacing(5).align_y(iced::Center);
            if b.current.parent().is_some() {
                nav = nav.push(styled_tooltip(
                    button(text("Up").size(12))
                        .style(secondary_btn(p))
                        .padding([5, 8])
                        .on_press(Message::WorkspaceGoUp(win)),
                    "Go to parent folder",
                    TooltipPosition::Bottom,
                    p,
                ));
            }
            nav = nav.push(styled_tooltip(
                button(text("Shell folder").size(12))
                    .style(secondary_btn(p))
                    .padding([5, 8])
                    .on_press(Message::WorkspaceFollowCwd(win)),
                "Sync to the active terminal’s working directory",
                TooltipPosition::Bottom,
                p,
            ));
            nav = nav.push(styled_tooltip(
                button(
                    text(if b.show_hidden {
                        "Hide dotfiles"
                    } else {
                        "Show dotfiles"
                    })
                    .size(12),
                )
                .style(chip_btn(p, b.show_hidden))
                .padding([5, 8])
                .on_press(Message::WorkspaceToggleHidden(win)),
                "Toggle hidden files and folders",
                TooltipPosition::Bottom,
                p,
            ));
            let path = crate::app::display_home_path(&b.current);
            let max_chars = ((sidebar_width - 78.0) / 7.5) as usize;
            let display =
                if let Some((i, _)) = path.char_indices().rev().nth(max_chars.saturating_sub(2)) {
                    format!("…{}", &path[i..])
                } else {
                    path.clone()
                };
            let location = styled_tooltip(
                text(display).font(Font::MONOSPACE).size(12).color(muted),
                path,
                TooltipPosition::Bottom,
                p,
            );
            let mut col = column![
                container(column![nav.wrap().vertical_spacing(4), location].spacing(9))
                    .width(Fill)
                    .padding([6, 4]),
            ]
            .spacing(2)
            .padding([6, 8]);
            if let Some(remote_host) = &data.connections.active_sftp_host {
                col = col.push(
                    button(
                        text(format!(
                            "Remote SFTP · {} ({})",
                            single_line_preview(&remote_host.name, 14),
                            single_line_preview(&data.connections.sftp_dir, 14)
                        ))
                        .size(10)
                        .color(green),
                    )
                    .style(secondary_btn(p))
                    .width(Fill)
                    .padding([3, 6])
                    .on_press(Message::RemoteOpenSftpBrowser(win)),
                );
            }

            if let Some(err) = &b.error {
                col = col.push(text(single_line_preview(err, 36)).size(10).color(red));
            }

            if let Some(prev) = &b.preview {
                let mut hdr = row![
                    button(text("← Files").size(10))
                        .style(secondary_btn(p))
                        .padding([2, 6])
                        .on_press(Message::WorkspaceClosePreview(win)),
                    button(text("Open").size(10)).padding([2, 6]).on_press(
                        Message::OpenWorkspaceFile(win, prev.path.to_string_lossy().into_owned(),)
                    ),
                ]
                .spacing(6)
                .align_y(iced::Center);
                if prev.sensitive {
                    hdr = hdr.push(text("⚠").size(11).color(warn));
                }
                col = col.push(hdr);
                col = col.push(
                    text(single_line_preview(&prev.rel_path, 30))
                        .font(Font::MONOSPACE)
                        .size(11)
                        .color(accent),
                );
                let body_text = if prev.is_binary {
                    format!("(binary file · {} bytes)", prev.total_bytes)
                } else {
                    prev.text.chars().take(1500).collect::<String>()
                };
                col = col.push(
                    container(text(body_text).font(Font::MONOSPACE).size(10).color(fg))
                        .width(Fill)
                        .padding(6)
                        .style(move |_| container::Style {
                            background: Some(crust.into()),
                            border: iced::Border {
                                color: border,
                                width: 1.0,
                                radius: 4.0.into(),
                            },
                            ..Default::default()
                        }),
                );
            } else if b.entries.is_empty() {
                col = col.push(text("Empty directory").size(11).color(muted));
            } else {
                for entry in b.entries.iter().take(b.visible_entries) {
                    let limit = if entry.is_dir {
                        max_chars.saturating_sub(3)
                    } else {
                        max_chars.saturating_sub(9)
                    };
                    let name = single_line_preview(&entry.name, limit.max(6));
                    let title = text(name)
                        .font(Font::MONOSPACE)
                        .size(12)
                        .color(if entry.sensitive {
                            warn
                        } else if entry.is_dir {
                            accent
                        } else {
                            fg
                        })
                        .wrapping(iced::advanced::text::Wrapping::None);
                    let mut line = row![]
                        .spacing(7)
                        .align_y(iced::Center)
                        .width(Fill)
                        .clip(true);
                    if entry.is_dir {
                        line = line.push(icon(IconKind::Workspace, 15.0, accent));
                    } else if entry.sensitive {
                        line = line.push(text("⚠").size(12).color(warn));
                    }
                    let action = if entry.is_dir {
                        Message::WorkspaceEnterDir(win, entry.path.clone())
                    } else {
                        Message::OpenWorkspaceFile(win, entry.path.to_string_lossy().into_owned())
                    };
                    let open = button(line.push(title))
                        .style(list_row_btn(p, false))
                        .width(Fill)
                        .padding([6, 4])
                        .on_press(action);
                    let mut file_row = row![styled_tooltip(
                        open,
                        entry.name.clone(),
                        TooltipPosition::Bottom,
                        p
                    )]
                    .spacing(3)
                    .align_y(iced::Center);
                    if !entry.is_dir {
                        let preview: Element<'_, Message> = if compact {
                            icon(IconKind::Search, 14.0, muted)
                        } else {
                            text("Preview").size(11).color(muted).into()
                        };
                        file_row = file_row.push(styled_tooltip(
                            button(preview)
                                .style(ghost_btn(p))
                                .padding([5, 6])
                                .on_press(Message::WorkspacePreviewFile(win, entry.path.clone())),
                            "Preview file",
                            TooltipPosition::Bottom,
                            p,
                        ));
                    }
                    col = col.push(file_row.width(Fill));
                }
                if b.visible_entries < b.entries.len() {
                    col = col.push(
                        button(
                            text(format!(
                                "Show more ({} of {})",
                                b.visible_entries,
                                b.entries.len()
                            ))
                            .size(12),
                        )
                        .style(secondary_btn(p))
                        .padding([6, 8])
                        .on_press(Message::WorkspaceShowMore(win)),
                    );
                } else if b.truncated {
                    col = col.push(
                        text(format!("Showing the first {} entries", b.entries.len()))
                            .size(11)
                            .color(muted),
                    );
                }
            }
            styled_scroll(col, p).height(Fill).into()
        }
        "search" => {
            let s = data.search;
            let mut col = column![
                row![
                    button(text("Search").size(10))
                        .padding([2, 6])
                        .style(accent_pill_btn(p))
                        .on_press(Message::WorkspaceSearchPrompt(win)),
                    button(text("Aa").size(10))
                        .style(chip_btn(p, s.case_sensitive))
                        .padding([2, 5])
                        .on_press(Message::WorkspaceSearchToggleCase(win)),
                    button(text("W").size(10))
                        .style(chip_btn(p, s.whole_word))
                        .padding([2, 5])
                        .on_press(Message::WorkspaceSearchToggleWord(win)),
                    button(text(".*").size(10))
                        .style(chip_btn(p, s.is_regex))
                        .padding([2, 5])
                        .on_press(Message::WorkspaceSearchToggleRegex(win)),
                ]
                .spacing(4)
                .align_y(iced::Center),
            ]
            .spacing(6)
            .padding([8, 8]);

            if !s.query.is_empty() {
                col = col.push(
                    row![
                        text(format!("Query: {}", single_line_preview(&s.query, 18)))
                            .font(Font::MONOSPACE)
                            .size(10)
                            .color(accent),
                        space::horizontal(),
                        button(text("×").size(11))
                            .style(list_row_btn(p, false))
                            .padding([1, 4])
                            .on_press(Message::WorkspaceSearchClear(win)),
                    ]
                    .align_y(iced::Center),
                );
            }

            if s.searching {
                col = col.push(
                    row![
                        text("Searching…").size(11).color(muted),
                        space::horizontal(),
                        button(text("Cancel").size(10))
                            .style(secondary_btn(p))
                            .padding([2, 6])
                            .on_press(Message::WorkspaceSearchCancel(win)),
                    ]
                    .align_y(iced::Center),
                );
            } else {
                match &s.outcome {
                    None => {
                        col = col.push(
                            text("Click Search or run Find in Workspace")
                                .size(11)
                                .color(muted),
                        );
                    }
                    Some(SearchOutcome::InvalidRegex(err)) => {
                        col = col.push(
                            text(format!("Invalid regex · {}", single_line_preview(err, 48)))
                                .size(10)
                                .color(red),
                        );
                    }
                    Some(SearchOutcome::Cancelled) => {
                        col = col.push(text("Search cancelled").size(11).color(muted));
                    }
                    Some(SearchOutcome::TimedOut {
                        groups,
                        total_matches,
                        ..
                    }) => {
                        col = col.push(
                            text(format!("Timed out · {total_matches} partial matches"))
                                .size(10)
                                .color(warn),
                        );
                        for group in groups.iter().take(25) {
                            col = push_search_group(col, win, group, surface, accent, fg, muted);
                        }
                    }
                    Some(SearchOutcome::Completed {
                        groups,
                        total_matches,
                        files_searched,
                        truncated,
                    }) => {
                        if groups.is_empty() {
                            col = col.push(
                                text(format!("No results ({files_searched} files scanned)"))
                                    .size(11)
                                    .color(muted),
                            );
                        } else {
                            let trunc_note = if *truncated { " (truncated)" } else { "" };
                            col = col.push(
                                text(format!(
                                    "{total_matches} matches in {} files{trunc_note}",
                                    groups.len()
                                ))
                                .size(10)
                                .color(muted),
                            );
                            for group in groups.iter().take(30) {
                                col =
                                    push_search_group(col, win, group, surface, accent, fg, muted);
                            }
                        }
                    }
                }
            }
            styled_scroll(col, p).height(Fill).into()
        }
        "git" => {
            let g = data.git;
            let mut col = column![
                row![
                    button(text("Refresh").size(10))
                        .style(secondary_btn(p))
                        .padding([2, 6])
                        .on_press(Message::GitRefresh(win)),
                    button(text("Pull").size(10))
                        .style(secondary_btn(p))
                        .padding([2, 6])
                        .on_press(Message::GitPull(win)),
                    button(text("Push").size(10))
                        .style(secondary_btn(p))
                        .padding([2, 6])
                        .on_press(Message::GitPush(win)),
                ]
                .spacing(4)
                .align_y(iced::Center),
                row![
                    button(text("Changes").size(10))
                        .style(chip_btn(p, g.tab == GitSubTab::Changes))
                        .padding([2, 6])
                        .on_press(Message::GitSelectTab(win, GitSubTab::Changes)),
                    button(text("Graph").size(10))
                        .style(chip_btn(p, g.tab == GitSubTab::Graph))
                        .padding([2, 6])
                        .on_press(Message::GitSelectTab(win, GitSubTab::Graph)),
                    button(text("Branches").size(10))
                        .style(chip_btn(p, g.tab == GitSubTab::Branches))
                        .padding([2, 6])
                        .on_press(Message::GitSelectTab(win, GitSubTab::Branches)),
                    button(text(format!("Stash ({})", g.stashes.len())).size(10))
                        .style(chip_btn(p, g.tab == GitSubTab::Stashes))
                        .padding([2, 6])
                        .on_press(Message::GitSelectTab(win, GitSubTab::Stashes)),
                ]
                .spacing(4)
                .align_y(iced::Center)
                .wrap()
                .vertical_spacing(4),
            ]
            .spacing(6)
            .padding([8, 8]);

            if let Some(err) = &g.error {
                col = col.push(text(single_line_preview(err, 36)).size(10).color(red));
            }

            if let Some(st) = &g.status {
                let mut branch_line = format!("⎇ {}", st.branch);
                if st.ahead > 0 || st.behind > 0 {
                    branch_line.push_str(&format!("  ↑{} ↓{}", st.ahead, st.behind));
                }
                col = col.push(
                    text(single_line_preview(&branch_line, 30))
                        .font(Font::MONOSPACE)
                        .size(11)
                        .color(accent),
                );

                match g.tab {
                    GitSubTab::Changes => {
                        col = col.push(
                            row![
                                button(text("Commit…").size(10))
                                    .padding([2, 7])
                                    .style(accent_pill_btn(p))
                                    .on_press(Message::GitCommitPrompt(win)),
                                button(text("+All").size(10))
                                    .style(secondary_btn(p))
                                    .padding([2, 6])
                                    .on_press(Message::GitStageAll(win)),
                                button(text("−All").size(10))
                                    .style(secondary_btn(p))
                                    .padding([2, 6])
                                    .on_press(Message::GitUnstageAll(win)),
                            ]
                            .spacing(4)
                            .align_y(iced::Center),
                        );

                        if let Some(disc_path) = &g.confirm_discard {
                            col = col.push(
                                container(
                                    column![
                                        text(format!(
                                            "Discard tracked edits in {}?",
                                            single_line_preview(disc_path, 22)
                                        ))
                                        .size(10)
                                        .color(warn),
                                        row![
                                            button(text("Discard").size(10))
                                                .style(danger_btn(p))
                                                .padding([2, 6])
                                                .on_press(Message::GitConfirmDiscard(
                                                    win,
                                                    disc_path.clone(),
                                                )),
                                            button(text("Cancel").size(10))
                                                .style(secondary_btn(p))
                                                .padding([2, 6])
                                                .on_press(Message::GitCancelDiscard(win)),
                                        ]
                                        .spacing(6),
                                    ]
                                    .spacing(4),
                                )
                                .width(Fill)
                                .padding(6)
                                .style(move |_| container::Style {
                                    background: Some(surface.into()),
                                    border: iced::Border {
                                        color: warn,
                                        width: 1.0,
                                        radius: 4.0.into(),
                                    },
                                    ..Default::default()
                                }),
                            );
                        }

                        if st.staged.is_empty() && st.unstaged.is_empty() && st.untracked.is_empty()
                        {
                            col = col.push(text("Working tree clean").size(11).color(green));
                        }

                        if !st.staged.is_empty() {
                            col = col.push(
                                text(format!("Staged ({})", st.staged.len()))
                                    .size(11)
                                    .color(green),
                            );
                            for item in st.staged.iter().take(40) {
                                col = col.push(
                                    row![
                                        text(item.kind.badge())
                                            .font(Font::MONOSPACE)
                                            .size(10)
                                            .color(green),
                                        text(single_line_preview(&item.path, 16))
                                            .font(Font::MONOSPACE)
                                            .size(10)
                                            .color(fg)
                                            .width(Fill),
                                        button(text("Diff").size(9))
                                            .style(secondary_btn(p))
                                            .padding([1, 4])
                                            .on_press(Message::GitOpenDiff {
                                                window: win,
                                                path: item.path.clone(),
                                                staged: true,
                                                untracked: false,
                                            }),
                                        button(text("−").size(10))
                                            .style(secondary_btn(p))
                                            .padding([1, 5])
                                            .on_press(Message::GitUnstageFile(
                                                win,
                                                item.path.clone(),
                                            )),
                                    ]
                                    .spacing(3)
                                    .align_y(iced::Center),
                                );
                            }
                        }

                        if !st.unstaged.is_empty() {
                            col = col.push(
                                text(format!("Unstaged ({})", st.unstaged.len()))
                                    .size(11)
                                    .color(warn),
                            );
                            for item in st.unstaged.iter().take(40) {
                                col = col.push(
                                    row![
                                        text(item.kind.badge())
                                            .font(Font::MONOSPACE)
                                            .size(10)
                                            .color(warn),
                                        text(single_line_preview(&item.path, 14))
                                            .font(Font::MONOSPACE)
                                            .size(10)
                                            .color(fg)
                                            .width(Fill),
                                        button(text("Diff").size(9))
                                            .style(secondary_btn(p))
                                            .padding([1, 4])
                                            .on_press(Message::GitOpenDiff {
                                                window: win,
                                                path: item.path.clone(),
                                                staged: false,
                                                untracked: false,
                                            }),
                                        button(text("+").size(10))
                                            .style(secondary_btn(p))
                                            .padding([1, 5])
                                            .on_press(Message::GitStageFile(
                                                win,
                                                item.path.clone(),
                                            )),
                                        button(text("↺").size(10))
                                            .style(secondary_btn(p))
                                            .padding([1, 4])
                                            .on_press(Message::GitRequestDiscard(
                                                win,
                                                item.path.clone(),
                                            )),
                                    ]
                                    .spacing(3)
                                    .align_y(iced::Center),
                                );
                            }
                        }

                        if !st.untracked.is_empty() {
                            col = col.push(
                                text(format!("Untracked ({})", st.untracked.len()))
                                    .size(11)
                                    .color(muted),
                            );
                            for item in st.untracked.iter().take(40) {
                                col = col.push(
                                    row![
                                        text("?").font(Font::MONOSPACE).size(10).color(muted),
                                        text(single_line_preview(&item.path, 16))
                                            .font(Font::MONOSPACE)
                                            .size(10)
                                            .color(fg)
                                            .width(Fill),
                                        button(text("Diff").size(9))
                                            .style(secondary_btn(p))
                                            .padding([1, 4])
                                            .on_press(Message::GitOpenDiff {
                                                window: win,
                                                path: item.path.clone(),
                                                staged: false,
                                                untracked: true,
                                            }),
                                        button(text("+").size(10))
                                            .style(secondary_btn(p))
                                            .padding([1, 5])
                                            .on_press(Message::GitStageFile(
                                                win,
                                                item.path.clone(),
                                            )),
                                    ]
                                    .spacing(3)
                                    .align_y(iced::Center),
                                );
                            }
                        }
                    }
                    GitSubTab::Graph => {
                        if g.commits.is_empty() {
                            col = col.push(text("No commits yet").size(11).color(muted));
                        } else {
                            for commit in g.commits.iter().take(30) {
                                let marker = if commit.parents.len() > 1 {
                                    "●╮"
                                } else {
                                    "● "
                                };
                                let mut hdr = row![
                                    text(marker).font(Font::MONOSPACE).size(10).color(accent),
                                    text(commit.short_hash.as_str())
                                        .font(Font::MONOSPACE)
                                        .size(10)
                                        .color(warn),
                                ]
                                .spacing(4)
                                .align_y(iced::Center);
                                if !commit.refs.is_empty() {
                                    hdr = hdr.push(
                                        text(single_line_preview(&commit.refs, 14))
                                            .size(9)
                                            .color(green),
                                    );
                                }
                                col = col.push(
                                    container(
                                        column![
                                            hdr,
                                            text(single_line_preview(&commit.subject, 28))
                                                .size(11)
                                                .color(fg),
                                            text(format!(
                                                "{} · {}",
                                                single_line_preview(&commit.author, 14),
                                                commit.relative_time
                                            ))
                                            .size(9)
                                            .color(muted),
                                        ]
                                        .spacing(2),
                                    )
                                    .width(Fill)
                                    .padding([4, 6])
                                    .style(move |_| {
                                        container::Style {
                                            background: Some(surface.into()),
                                            border: iced::Border {
                                                radius: 4.0.into(),
                                                ..Default::default()
                                            },
                                            ..Default::default()
                                        }
                                    }),
                                );
                            }
                        }
                    }
                    GitSubTab::Branches => {
                        col = col.push(
                            row![
                                button(text("+ New Branch…").size(10))
                                    .style(accent_pill_btn(p))
                                    .padding([2, 7])
                                    .on_press(Message::GitCreateBranchPrompt(win)),
                            ]
                            .spacing(4),
                        );
                        if g.branches.is_empty() {
                            col = col.push(text("No local branches yet").size(11).color(muted));
                        } else {
                            for br in &g.branches {
                                let mut r = row![
                                    text(if br.current { "●" } else { "○" })
                                        .size(10)
                                        .color(if br.current { green } else { muted }),
                                    text(single_line_preview(&br.name, 16))
                                        .font(Font::MONOSPACE)
                                        .size(11)
                                        .color(if br.current { accent } else { fg })
                                        .width(Fill),
                                ]
                                .spacing(4)
                                .align_y(iced::Center);
                                if !br.current {
                                    r = r
                                        .push(
                                            button(text("Switch").size(9))
                                                .style(secondary_btn(p))
                                                .padding([2, 5])
                                                .on_press(Message::GitCheckoutBranch(
                                                    win,
                                                    br.name.clone(),
                                                )),
                                        )
                                        .push(
                                            button(text("Del").size(9).color(red))
                                                .style(secondary_btn(p))
                                                .padding([2, 5])
                                                .on_press(Message::GitDeleteBranch(
                                                    win,
                                                    br.name.clone(),
                                                )),
                                        );
                                }
                                col = col.push(r);
                            }
                        }
                    }
                    GitSubTab::Stashes => {
                        col = col.push(
                            row![
                                button(text("Stash…").size(10))
                                    .style(accent_pill_btn(p))
                                    .padding([2, 7])
                                    .on_press(Message::GitStashPushPrompt(win)),
                                button(text("Stash +Untracked").size(10))
                                    .style(secondary_btn(p))
                                    .padding([2, 6])
                                    .on_press(Message::GitStashPushUntracked(win)),
                            ]
                            .spacing(4)
                            .wrap()
                            .vertical_spacing(4),
                        );
                        if g.stashes.is_empty() {
                            col = col.push(text("No stashes yet").size(11).color(muted));
                        } else {
                            for st_item in &g.stashes {
                                col = col.push(
                                    container(
                                        column![
                                            row![
                                                text(st_item.reference.as_str())
                                                    .font(Font::MONOSPACE)
                                                    .size(10)
                                                    .color(accent),
                                                text(single_line_preview(&st_item.branch, 14))
                                                    .size(9)
                                                    .color(muted),
                                            ]
                                            .spacing(6)
                                            .align_y(iced::Center),
                                            text(single_line_preview(&st_item.message, 32))
                                                .size(11)
                                                .color(fg),
                                            row![
                                                button(text("Pop").size(9))
                                                    .style(accent_pill_btn(p))
                                                    .padding([2, 6])
                                                    .on_press(Message::GitStashPop(
                                                        win,
                                                        st_item.index
                                                    )),
                                                button(text("Apply").size(9))
                                                    .style(secondary_btn(p))
                                                    .padding([2, 6])
                                                    .on_press(Message::GitStashApply(
                                                        win,
                                                        st_item.index
                                                    )),
                                                button(text("Drop").size(9).color(red))
                                                    .style(secondary_btn(p))
                                                    .padding([2, 6])
                                                    .on_press(Message::GitStashDrop(
                                                        win,
                                                        st_item.index
                                                    )),
                                            ]
                                            .spacing(4),
                                        ]
                                        .spacing(3),
                                    )
                                    .width(Fill)
                                    .padding([5, 6])
                                    .style(move |_| {
                                        container::Style {
                                            background: Some(surface.into()),
                                            border: iced::Border {
                                                radius: 4.0.into(),
                                                ..Default::default()
                                            },
                                            ..Default::default()
                                        }
                                    }),
                                );
                            }
                        }
                    }
                }
            } else if g.error.is_none() {
                col = col.push(
                    text("Click Refresh to inspect repository")
                        .size(11)
                        .color(muted),
                );
            }
            styled_scroll(col, p).height(Fill).into()
        }
        "scripts" => {
            let mut col = column![
                row![
                    text(format!("Scripts ({})", data.scripts.tasks.len()))
                        .size(12)
                        .color(accent),
                    space::horizontal(),
                    button(text("Refresh").size(10))
                        .style(secondary_btn(p))
                        .padding([2, 6])
                        .on_press(Message::ScriptsRefresh(win)),
                ]
                .align_y(iced::Center),
            ]
            .spacing(6)
            .padding([8, 8]);

            if data.scripts.tasks.is_empty() {
                col = col.push(
                    text("No project manifests found (npm, Cargo, Make, Python, Compose, Deno, Taskfile)")
                        .size(11)
                        .color(muted),
                );
            } else {
                for task in data.scripts.tasks.iter().take(60) {
                    col = col.push(
                        container(
                            row![
                                column![
                                    row![
                                        text(task.source.label()).size(9).color(accent),
                                        text(single_line_preview(&task.name, 16))
                                            .font(Font::MONOSPACE)
                                            .size(11)
                                            .color(fg),
                                    ]
                                    .spacing(5)
                                    .align_y(iced::Center),
                                    text(single_line_preview(&task.display_command, 26))
                                        .font(Font::MONOSPACE)
                                        .size(9)
                                        .color(muted),
                                ]
                                .spacing(2)
                                .width(Fill),
                                button(text("Run").size(10))
                                    .padding([2, 7])
                                    .style(accent_pill_btn(p))
                                    .on_press(Message::ScriptsRunTask(win, task.id.clone())),
                            ]
                            .spacing(4)
                            .align_y(iced::Center),
                        )
                        .width(Fill)
                        .padding([4, 6])
                        .style(card_style(p)),
                    );
                }
            }
            styled_scroll(col, p).height(Fill).into()
        }
        "profiles" => {
            let mut col = column![
                row![
                    text("Shell Profiles").size(12).color(accent),
                    space::horizontal(),
                    button(text("+ Profile").size(10))
                        .padding([2, 6])
                        .style(accent_pill_btn(p))
                        .on_press(Message::AddProfilePrompt(win)),
                ]
                .align_y(iced::Center),
            ]
            .spacing(5)
            .padding([8, 8]);
            if let Some(err) = data.profiles_error {
                col = col.push(text(err).size(10).color(red));
            }
            if data.profiles.is_empty() {
                col = col.push(text("No custom shell profiles yet").size(11).color(muted));
            } else {
                for prof in data.profiles {
                    col = col.push(
                        row![
                            button(
                                column![
                                    text(prof.name.as_str()).size(12).color(fg),
                                    text(prof.program.as_str())
                                        .font(Font::MONOSPACE)
                                        .size(10)
                                        .color(muted),
                                ]
                                .spacing(1)
                            )
                            .style(list_row_btn(p, false))
                            .width(Fill)
                            .padding([2, 4])
                            .on_press(Message::LaunchShellProfile(win, prof.id.clone())),
                            button(text("×").size(11).color(muted))
                                .style(list_row_btn(p, false))
                                .padding([2, 4])
                                .on_press(Message::DeleteShellProfile(win, prof.id.clone())),
                        ]
                        .spacing(4)
                        .align_y(iced::Center),
                    );
                }
            }

            col = col.push(
                container(space::horizontal())
                    .width(Fill)
                    .height(1)
                    .style(move |_| container::Style {
                        background: Some(border.into()),
                        ..Default::default()
                    }),
            );
            col = col.push(text("Named Workspaces").size(12).color(accent));
            col = col.push(
                row![
                    button(text("+ Save As…").size(10))
                        .padding([3, 6])
                        .style(accent_pill_btn(p))
                        .on_press(Message::SaveNamedWorkspacePrompt(win)),
                    button(text("Save Session").size(10))
                        .style(secondary_btn(p))
                        .padding([3, 6])
                        .on_press(Message::SaveSessionNow(win)),
                ]
                .spacing(6),
            );
            if data.named_workspaces.is_empty() {
                col = col.push(text("No named workspaces saved yet").size(11).color(muted));
            } else {
                for name in data.named_workspaces.keys() {
                    col = col.push(
                        row![
                            button(text(name.as_str()).size(12).color(fg))
                                .style(list_row_btn(p, false))
                                .width(Fill)
                                .padding([2, 4])
                                .on_press(Message::RestoreNamedWorkspace(win, name.clone())),
                            button(text("×").size(11).color(muted))
                                .style(list_row_btn(p, false))
                                .padding([2, 4])
                                .on_press(Message::DeleteNamedWorkspace(win, name.clone())),
                        ]
                        .spacing(4)
                        .align_y(iced::Center),
                    );
                }
            }
            styled_scroll(col, p).height(Fill).into()
        }
        "snippets" => {
            let mut col = column![
                row![
                    text("Snippets").size(12).color(accent),
                    space::horizontal(),
                    button(text("+ Add").size(10))
                        .padding([2, 7])
                        .style(accent_pill_btn(p))
                        .on_press(Message::AddSnippetPrompt(win)),
                ]
                .align_y(iced::Center),
            ]
            .spacing(6)
            .padding([8, 8]);
            if data.snippets.is_empty() {
                col = col.push(
                    text("No snippets yet · click + Add to save commands")
                        .size(11)
                        .color(muted),
                );
            } else {
                for snip in data.snippets {
                    let preview = single_line_preview(&snip.content, 28);
                    col = col.push(
                        container(
                            row![
                                column![
                                    text(snip.name.as_str()).size(12).color(fg),
                                    text(preview).font(Font::MONOSPACE).size(10).color(muted),
                                ]
                                .spacing(2)
                                .width(Fill),
                                button(text("Inject").size(10))
                                    .padding([2, 6])
                                    .style(accent_pill_btn(p))
                                    .on_press(Message::InjectSnippet(win, snip.id.clone())),
                                button(text("×").size(11).color(muted))
                                    .style(list_row_btn(p, false))
                                    .padding([2, 4])
                                    .on_press(Message::DeleteSnippet(win, snip.id.clone())),
                            ]
                            .spacing(4)
                            .align_y(iced::Center),
                        )
                        .width(Fill)
                        .padding([4, 6])
                        .style(card_style(p)),
                    );
                }
            }
            styled_scroll(col, p).height(Fill).into()
        }
        "clipboard" => {
            let mut col = column![
                row![
                    text(format!("Clipboard ({})", data.clipboard.len()))
                        .size(12)
                        .color(accent),
                    space::horizontal(),
                    button(text("Clear").size(10))
                        .style(secondary_btn(p))
                        .padding([2, 6])
                        .on_press(Message::ClearClipboard(win)),
                ]
                .align_y(iced::Center),
            ]
            .spacing(6)
            .padding([8, 8]);
            if data.clipboard.is_empty() {
                col = col.push(
                    text("Copied or pasted items appear here")
                        .size(11)
                        .color(muted),
                );
            } else {
                for entry in data.clipboard.iter().take(40) {
                    let preview = single_line_preview(&entry.text, 26);
                    col = col.push(
                        container(
                            column![
                                text(preview).font(Font::MONOSPACE).size(11).color(fg),
                                row![
                                    button(text("Paste").size(10)).padding([2, 6]).on_press(
                                        Message::PasteClipboardItem(win, entry.id.clone())
                                    ),
                                    button(text("View").size(10))
                                        .style(secondary_btn(p))
                                        .padding([2, 6])
                                        .on_press(Message::PreviewClipboardItem(
                                            win,
                                            entry.id.clone()
                                        )),
                                    button(text("Copy").size(10))
                                        .style(secondary_btn(p))
                                        .padding([2, 6])
                                        .on_press(Message::CopyClipboardItem(
                                            win,
                                            entry.id.clone()
                                        )),
                                    space::horizontal(),
                                    button(text("×").size(11).color(muted))
                                        .style(list_row_btn(p, false))
                                        .padding([2, 4])
                                        .on_press(Message::DeleteClipboardItem(
                                            win,
                                            entry.id.clone()
                                        )),
                                ]
                                .spacing(4)
                                .align_y(iced::Center),
                            ]
                            .spacing(4),
                        )
                        .width(Fill)
                        .padding([5, 6])
                        .style(card_style(p)),
                    );
                }
            }
            styled_scroll(col, p).height(Fill).into()
        }
        "history" => {
            let log_label = if data.history_logging {
                "Log: ON"
            } else {
                "Log: OFF"
            };
            let log_color = if data.history_logging { green } else { warn };
            let mut col = column![
                row![
                    button(text(log_label).size(10).color(log_color))
                        .style(secondary_btn(p))
                        .padding([2, 6])
                        .on_press(Message::ToggleHistoryLogging(win)),
                    button(text("Search").size(10))
                        .padding([2, 6])
                        .style(accent_pill_btn(p))
                        .on_press(Message::SearchHistoryPrompt(win)),
                    space::horizontal(),
                    button(text("Clear").size(10))
                        .style(secondary_btn(p))
                        .padding([2, 6])
                        .on_press(Message::ClearHistory(win)),
                ]
                .spacing(4)
                .align_y(iced::Center),
            ]
            .spacing(6)
            .padding([8, 8]);

            if let Some(err) = data.history_error {
                col = col.push(
                    row![
                        text(single_line_preview(err, 28)).size(10).color(red),
                        space::horizontal(),
                        button(text("Retry").size(10))
                            .padding([2, 6])
                            .style(accent_pill_btn(p))
                            .on_press(Message::RetryHistoryDb(win)),
                    ]
                    .align_y(iced::Center),
                );
            }

            if let Some(viewer) = data.history_viewer {
                col = col.push(
                    row![
                        button(text("← Back").size(10))
                            .style(secondary_btn(p))
                            .padding([2, 6])
                            .on_press(Message::CloseHistoryViewer(win)),
                        text(single_line_preview(&viewer.title, 14))
                            .size(11)
                            .color(accent),
                        space::horizontal(),
                        button(text("Tab").size(10))
                            .style(secondary_btn(p))
                            .padding([2, 5])
                            .on_press(Message::PromoteHistoryViewer(win, PreviewOpenMode::Tab)),
                        button(text("Modal").size(10))
                            .style(secondary_btn(p))
                            .padding([2, 5])
                            .on_press(Message::PromoteHistoryViewer(win, PreviewOpenMode::Modal)),
                    ]
                    .spacing(4)
                    .align_y(iced::Center),
                );
                if viewer.page.has_more {
                    col = col.push(
                        button(text("Load Older Scrollback").size(10))
                            .padding([3, 8])
                            .style(accent_pill_btn(p))
                            .on_press(Message::LoadOlderScrollback(win)),
                    );
                }
                col = col.push(
                    container(
                        text(viewer.output())
                            .font(Font::MONOSPACE)
                            .size(10)
                            .color(fg),
                    )
                    .width(Fill)
                    .padding(6)
                    .style(move |_| container::Style {
                        background: Some(crust.into()),
                        border: iced::Border {
                            color: border,
                            width: 1.0,
                            radius: 4.0.into(),
                        },
                        ..Default::default()
                    }),
                );
            } else {
                if !data.history_query.is_empty() {
                    col = col.push(
                        row![
                            text(format!("Filter: {}", data.history_query))
                                .size(11)
                                .color(accent),
                            space::horizontal(),
                            button(text("×").size(11))
                                .style(list_row_btn(p, false))
                                .padding([1, 4])
                                .on_press(Message::ClearHistoryFilter(win)),
                        ]
                        .align_y(iced::Center),
                    );
                }
                if data.history_sessions.is_empty() {
                    col = col.push(text("No terminal sessions recorded").size(11).color(muted));
                } else {
                    for sess in data.history_sessions.iter().take(40) {
                        col = col.push(
                            container(
                                row![
                                    column![
                                        text(single_line_preview(&sess.title, 20))
                                            .size(11)
                                            .color(fg),
                                        text(format!("{} chunks", sess.chunk_count))
                                            .size(10)
                                            .color(muted),
                                    ]
                                    .spacing(1)
                                    .width(Fill),
                                    button(text("View").size(10)).padding([2, 6]).on_press(
                                        Message::ViewHistorySession(win, sess.id.clone())
                                    ),
                                    button(text("×").size(11).color(muted))
                                        .style(list_row_btn(p, false))
                                        .padding([2, 4])
                                        .on_press(Message::DeleteHistorySession(
                                            win,
                                            sess.id.clone()
                                        )),
                                ]
                                .spacing(4)
                                .align_y(iced::Center),
                            )
                            .width(Fill)
                            .padding([4, 6])
                            .style(card_style(p)),
                        );
                    }
                }
            }
            styled_scroll(col, p).height(Fill).into()
        }
        "connections" => {
            let c = data.connections;
            let mut col = column![
                row![
                    button(text("Hosts").size(10))
                        .style(chip_btn(p, c.tab == ConnectionsTab::Hosts))
                        .padding([2, 6])
                        .on_press(Message::RemoteSelectTab(win, ConnectionsTab::Hosts)),
                    button(text("SFTP").size(10))
                        .style(chip_btn(p, c.tab == ConnectionsTab::Sftp))
                        .padding([2, 6])
                        .on_press(Message::RemoteSelectTab(win, ConnectionsTab::Sftp)),
                    space::horizontal(),
                    button(text("+ Host").size(10))
                        .style(secondary_btn(p))
                        .padding([2, 6])
                        .on_press(Message::RemoteAddHostPrompt(win)),
                    button(text("Ref").size(10))
                        .style(secondary_btn(p))
                        .padding([2, 6])
                        .on_press(Message::RemoteRefresh(win)),
                ]
                .spacing(4)
                .align_y(iced::Center),
            ]
            .spacing(6)
            .padding(8);

            if let Some(err) = data.ssh_hosts_error.or(c.error.as_deref()) {
                col = col.push(
                    container(text(single_line_preview(err, 90)).size(10).color(red))
                        .width(Fill)
                        .padding([4, 6])
                        .style(move |_| container::Style {
                            background: Some(surface.into()),
                            border: iced::Border {
                                color: red,
                                width: 1.0,
                                radius: 4.0.into(),
                            },
                            ..Default::default()
                        }),
                );
            }
            if let Some(note) = &c.notice {
                col = col.push(text(single_line_preview(note, 72)).size(10).color(green));
            }

            if let Some(pending) = &c.pending_trust {
                match &pending.decision {
                    TrustDecision::Unknown {
                        host_pattern,
                        presented,
                    } => {
                        col = col.push(
                            container(
                                column![
                                    text("Verify SSH Host Key").size(11).color(warn),
                                    text(format!("{} ({})", host_pattern, presented.key_type))
                                        .size(10)
                                        .color(fg),
                                    text(presented.fingerprint.clone())
                                        .font(Font::MONOSPACE)
                                        .size(9)
                                        .wrapping(iced::widget::text::Wrapping::Glyph)
                                        .color(accent),
                                    row![
                                        button(text("Trust & Connect").size(10))
                                            .style(accent_pill_btn(p))
                                            .padding([2, 6])
                                            .on_press(Message::RemoteTrustApprove(win)),
                                        button(text("Cancel").size(10))
                                            .style(secondary_btn(p))
                                            .padding([2, 6])
                                            .on_press(Message::RemoteTrustCancel(win)),
                                    ]
                                    .spacing(4),
                                ]
                                .spacing(4),
                            )
                            .width(Fill)
                            .padding(6)
                            .style(move |_| container::Style {
                                background: Some(crust.into()),
                                border: iced::Border {
                                    color: warn,
                                    width: 1.0,
                                    radius: 4.0.into(),
                                },
                                ..Default::default()
                            }),
                        );
                    }
                    TrustDecision::Changed {
                        host_pattern,
                        expected,
                        presented,
                    } => {
                        col = col.push(
                            container(
                                column![
                                    text("HOST KEY CHANGED · BLOCKED").size(11).color(red),
                                    text(host_pattern.clone()).size(10).color(fg),
                                    text(format!("Expected: {}", expected.fingerprint))
                                        .font(Font::MONOSPACE)
                                        .size(9)
                                        .wrapping(iced::widget::text::Wrapping::Glyph)
                                        .color(muted),
                                    text(format!("Received: {}", presented.fingerprint))
                                        .font(Font::MONOSPACE)
                                        .size(9)
                                        .wrapping(iced::widget::text::Wrapping::Glyph)
                                        .color(red),
                                    row![
                                        button(text("Dismiss").size(10))
                                            .style(secondary_btn(p))
                                            .padding([2, 6])
                                            .on_press(Message::RemoteTrustCancel(win)),
                                        button(text("Replace Key").size(10))
                                            .style(danger_btn(p))
                                            .padding([2, 6])
                                            .on_press(Message::RemoteTrustReplace(win)),
                                    ]
                                    .spacing(4),
                                ]
                                .spacing(3),
                            )
                            .width(Fill)
                            .padding(6)
                            .style(move |_| container::Style {
                                background: Some(crust.into()),
                                border: iced::Border {
                                    color: red,
                                    width: 1.0,
                                    radius: 4.0.into(),
                                },
                                ..Default::default()
                            }),
                        );
                    }
                    TrustDecision::Trusted { .. } => {}
                }
            }

            match c.tab {
                ConnectionsTab::Hosts => {
                    col = col.push(text("Saved SSH Hosts").size(11).color(accent));
                    if data.ssh_hosts.is_empty() {
                        col = col.push(
                            text("No saved hosts yet. Click + Host to add one.")
                                .size(11)
                                .color(muted),
                        );
                    } else {
                        for host in data.ssh_hosts {
                            let is_connected =
                                c.active_sftp_host.as_ref().is_some_and(|h| h.id == host.id);
                            let auth_badge = if host.has_keyring_secret {
                                format!("{} · Keyring", host.auth_type.label())
                            } else {
                                host.auth_type.label().to_owned()
                            };
                            col = col.push(
                                container(
                                    column![
                                        row![
                                            text(single_line_preview(&host.name, 18))
                                                .size(11)
                                                .color(if is_connected { green } else { fg }),
                                            space::horizontal(),
                                            text(auth_badge).size(9).color(muted),
                                        ]
                                        .align_y(iced::Center),
                                        text(single_line_preview(&host.display_target(), 30))
                                            .font(Font::MONOSPACE)
                                            .size(10)
                                            .color(muted),
                                        row![
                                            button(text("SSH").size(10))
                                                .style(accent_pill_btn(p))
                                                .padding([2, 6])
                                                .on_press(Message::RemoteConnectSsh(
                                                    win,
                                                    host.id.clone()
                                                )),
                                            button(
                                                text(if is_connected { "Browse" } else { "SFTP" })
                                                    .size(10)
                                            )
                                            .style(secondary_btn(p))
                                            .padding([2, 6])
                                            .on_press(
                                                Message::RemoteConnectSftp(win, host.id.clone())
                                            ),
                                            button(text("Auth").size(10))
                                                .style(secondary_btn(p))
                                                .padding([2, 5])
                                                .on_press(Message::RemotePromptSecret(
                                                    win,
                                                    host.id.clone()
                                                )),
                                            button(text("+Tunnel").size(10))
                                                .style(secondary_btn(p))
                                                .padding([2, 5])
                                                .on_press(Message::RemoteAddTunnelPrompt(
                                                    win,
                                                    host.id.clone()
                                                )),
                                            button(text("Edit").size(10))
                                                .style(secondary_btn(p))
                                                .padding([2, 5])
                                                .on_press(Message::RemoteEditHostPrompt(
                                                    win,
                                                    host.id.clone()
                                                )),
                                            button(text("×").size(11).color(muted))
                                                .style(list_row_btn(p, false))
                                                .padding([2, 4])
                                                .on_press(Message::RemoteDeleteHost(
                                                    win,
                                                    host.id.clone()
                                                )),
                                        ]
                                        .spacing(3)
                                        .align_y(iced::Center)
                                        .wrap()
                                        .vertical_spacing(3),
                                        column(host.tunnels.iter().map(|t| {
                                            let active_pid = data
                                                .active_tunnels
                                                .iter()
                                                .find(|a| a.tunnel.id == t.id)
                                                .map(|a| a.pid);
                                            let action_btn = if active_pid.is_some() {
                                                button(text("Stop").size(9))
                                                    .style(danger_btn(p))
                                                    .padding([1, 5])
                                                    .on_press(Message::RemoteStopTunnel(
                                                        win,
                                                        t.id.clone(),
                                                    ))
                                            } else {
                                                button(text("Start").size(9))
                                                    .style(secondary_btn(p))
                                                    .padding([1, 5])
                                                    .on_press(Message::RemoteStartTunnel(
                                                        win,
                                                        host.id.clone(),
                                                        t.id.clone(),
                                                    ))
                                            };
                                            row![
                                                text(if active_pid.is_some() {
                                                    "●"
                                                } else {
                                                    "○"
                                                })
                                                .size(9)
                                                .color(if active_pid.is_some() {
                                                    green
                                                } else {
                                                    muted
                                                }),
                                                text(single_line_preview(&t.display_summary(), 22))
                                                    .font(Font::MONOSPACE)
                                                    .size(9)
                                                    .color(if active_pid.is_some() {
                                                        green
                                                    } else {
                                                        fg
                                                    })
                                                    .width(Fill),
                                                action_btn,
                                                button(text("×").size(10).color(muted))
                                                    .style(list_row_btn(p, false))
                                                    .padding([1, 3])
                                                    .on_press(Message::RemoteDeleteTunnel(
                                                        win,
                                                        host.id.clone(),
                                                        t.id.clone(),
                                                    )),
                                            ]
                                            .spacing(3)
                                            .align_y(iced::Center)
                                            .into()
                                        }))
                                        .spacing(2),
                                    ]
                                    .spacing(3),
                                )
                                .width(Fill)
                                .padding([5, 6])
                                .style(move |_| container::Style {
                                    background: Some(surface.into()),
                                    border: iced::Border {
                                        color: if is_connected { green } else { border },
                                        width: if is_connected { 1.0 } else { 0.0 },
                                        radius: 4.0.into(),
                                    },
                                    ..Default::default()
                                }),
                            );
                        }
                    }

                    col = col.push(
                        text("SSH Config Aliases (~/.ssh/config)")
                            .size(11)
                            .color(accent),
                    );
                    if c.aliases.is_empty() {
                        col = col.push(
                            text("No aliases found in ~/.ssh/config.")
                                .size(11)
                                .color(muted),
                        );
                    } else {
                        for alias in c.aliases.iter().take(30) {
                            let target = format!(
                                "{}@{}:{}",
                                alias.username.as_deref().unwrap_or("default"),
                                alias.effective_host(),
                                alias.port
                            );
                            col = col.push(
                                container(
                                    row![
                                        column![
                                            text(single_line_preview(&alias.alias, 18))
                                                .size(11)
                                                .color(fg),
                                            text(single_line_preview(&target, 24))
                                                .font(Font::MONOSPACE)
                                                .size(9)
                                                .color(muted),
                                        ]
                                        .spacing(1)
                                        .width(Fill),
                                        button(text("SSH").size(10))
                                            .style(secondary_btn(p))
                                            .padding([2, 6])
                                            .on_press(Message::RemoteConnectAliasSsh(
                                                win,
                                                alias.alias.clone()
                                            )),
                                        button(text("SFTP").size(10))
                                            .style(secondary_btn(p))
                                            .padding([2, 5])
                                            .on_press(Message::RemoteConnectAliasSftp(
                                                win,
                                                alias.alias.clone()
                                            )),
                                    ]
                                    .spacing(4)
                                    .align_y(iced::Center),
                                )
                                .width(Fill)
                                .padding([4, 6])
                                .style(card_style(p)),
                            );
                        }
                    }

                    if !c.detected.is_empty() {
                        col = col.push(text("Detected SSH Targets").size(11).color(accent));
                        for det in c.detected.iter().take(12) {
                            col = col.push(
                                container(
                                    row![
                                        column![
                                            text(single_line_preview(&det.target, 22))
                                                .size(11)
                                                .color(fg),
                                            text(format!("PID {} · port {}", det.pid, det.port))
                                                .size(9)
                                                .color(muted),
                                        ]
                                        .spacing(1)
                                        .width(Fill),
                                        button(text("SFTP").size(10))
                                            .style(secondary_btn(p))
                                            .padding([2, 5])
                                            .on_press(Message::RemoteConnectDetectedSftp(
                                                win,
                                                det.clone()
                                            )),
                                    ]
                                    .spacing(4)
                                    .align_y(iced::Center),
                                )
                                .width(Fill)
                                .padding([4, 6])
                                .style(card_style(p)),
                            );
                        }
                    }
                }
                ConnectionsTab::Sftp => {
                    if let (Some(host), Some(conn_id)) =
                        (&c.active_sftp_host, c.active_sftp_connection_id)
                    {
                        col = col.push(
                            row![
                                text(format!(
                                    "{} (#{conn_id})",
                                    single_line_preview(&host.name, 16)
                                ))
                                .size(11)
                                .color(green),
                                space::horizontal(),
                                button(text("Disconnect").size(10))
                                    .style(danger_btn(p))
                                    .padding([2, 6])
                                    .on_press(Message::RemoteDisconnectSftp(win)),
                            ]
                            .align_y(iced::Center),
                        );

                        let policy_label = match c.sftp_conflict_policy {
                            ConflictPolicy::FailIfExists => "Fail",
                            ConflictPolicy::Overwrite => "Over",
                            ConflictPolicy::AutoRename => "Ren",
                        };
                        col = col.push(
                            row![
                                button(text("↑ Up").size(10))
                                    .style(secondary_btn(p))
                                    .padding([2, 5])
                                    .on_press(Message::RemoteSftpGoUp(win)),
                                button(text("Home").size(10))
                                    .style(secondary_btn(p))
                                    .padding([2, 5])
                                    .on_press(Message::RemoteSftpGoHome(win)),
                                button(
                                    text(if c.sftp_show_hidden { ".on" } else { ".off" }).size(10)
                                )
                                .style(chip_btn(p, c.sftp_show_hidden))
                                .padding([2, 5])
                                .on_press(Message::RemoteSftpToggleHidden(win)),
                                button(text("Upload").size(10))
                                    .style(accent_pill_btn(p))
                                    .padding([2, 5])
                                    .on_press(Message::RemoteSftpUploadPrompt(win)),
                                button(text(policy_label).size(10))
                                    .style(secondary_btn(p))
                                    .padding([2, 5])
                                    .on_press(Message::RemoteSftpCycleConflict(win)),
                            ]
                            .spacing(3)
                            .align_y(iced::Center),
                        );

                        col = col.push(
                            text(single_line_preview(&c.sftp_dir, 36))
                                .font(Font::MONOSPACE)
                                .size(10)
                                .color(accent),
                        );

                        if let Some(status) = &c.sftp_transfer_status {
                            let mut tr = row![
                                text(single_line_preview(status, 34))
                                    .size(10)
                                    .color(green)
                                    .width(Fill),
                            ]
                            .spacing(4)
                            .align_y(iced::Center);
                            if c.sftp_transferring {
                                tr = tr.push(
                                    button(text("Cancel").size(10))
                                        .style(danger_btn(p))
                                        .padding([2, 5])
                                        .on_press(Message::RemoteSftpCancelTransfer(win)),
                                );
                            }
                            col = col.push(tr);
                        }

                        if c.sftp_loading {
                            col = col.push(text("Loading remote directory…").size(10).color(muted));
                        }

                        if let Some(pre) = &c.sftp_preview {
                            let head = format!(
                                "Preview: {} ({} B{})",
                                single_line_preview(
                                    pre.path.rsplit('/').next().unwrap_or(&pre.path),
                                    20
                                ),
                                pre.total_bytes,
                                if pre.truncated { ", truncated" } else { "" }
                            );
                            let snippet: String =
                                pre.text.lines().take(6).collect::<Vec<_>>().join("\n");
                            col = col.push(
                                container(
                                    column![
                                        row![
                                            text(head).size(10).color(accent).width(Fill),
                                            button(text("×").size(10))
                                                .style(list_row_btn(p, false))
                                                .padding([0, 4])
                                                .on_press(Message::RemoteSftpClosePreview(win)),
                                        ],
                                        text(snippet).font(Font::MONOSPACE).size(10).color(fg),
                                    ]
                                    .spacing(3),
                                )
                                .width(Fill)
                                .padding(6)
                                .style(move |_| container::Style {
                                    background: Some(crust.into()),
                                    border: iced::Border {
                                        color: border,
                                        width: 1.0,
                                        radius: 4.0.into(),
                                    },
                                    ..Default::default()
                                }),
                            );
                        }

                        if c.sftp_entries.is_empty() && !c.sftp_loading {
                            col = col.push(text("(empty remote directory)").size(11).color(muted));
                        } else {
                            for entry in c.sftp_entries.iter().take(120) {
                                let label = if entry.is_dir {
                                    format!("▸ {}/", single_line_preview(&entry.name, 20))
                                } else {
                                    single_line_preview(&entry.name, 18)
                                };
                                let mut r = row![].spacing(3).align_y(iced::Center);
                                if entry.is_dir {
                                    r = r.push(
                                        button(text(label).size(11).color(accent))
                                            .style(list_row_btn(p, false))
                                            .width(Fill)
                                            .padding([3, 4])
                                            .on_press(Message::RemoteSftpEnterDir(
                                                win,
                                                entry.path.clone(),
                                            )),
                                    );
                                } else {
                                    r = r.push(
                                        button(text(label).size(11).color(fg))
                                            .style(list_row_btn(p, false))
                                            .width(Fill)
                                            .padding([3, 4])
                                            .on_press(Message::RemoteSftpOpenFile(
                                                win,
                                                entry.path.clone(),
                                            )),
                                    );
                                    r = r.push(
                                        button(text("Pre").size(9))
                                            .style(secondary_btn(p))
                                            .padding([1, 4])
                                            .on_press(Message::RemoteSftpPreviewFile(
                                                win,
                                                entry.path.clone(),
                                            )),
                                    );
                                    r = r.push(
                                        button(text("DL").size(9))
                                            .style(secondary_btn(p))
                                            .padding([1, 4])
                                            .on_press(Message::RemoteSftpDownloadFile(
                                                win,
                                                entry.path.clone(),
                                            )),
                                    );
                                }
                                col = col.push(container(r).width(Fill).padding([1, 3]).style(
                                    move |_| container::Style {
                                        background: Some(surface.into()),
                                        border: iced::Border {
                                            radius: 3.0.into(),
                                            ..Default::default()
                                        },
                                        ..Default::default()
                                    },
                                ));
                            }
                        }
                    } else {
                        col = col.push(
                            text("No active SFTP session. Connect from the Hosts tab.")
                                .size(11)
                                .color(muted),
                        );
                    }
                }
            }
            styled_scroll(col, p).height(Fill).into()
        }
        "docker" => {
            let d = data.docker;
            let mut col = column![
                row![
                    button(text("Containers").size(10))
                        .style(chip_btn(p, d.tab == DockerSubTab::Containers))
                        .padding([2, 6])
                        .on_press(Message::DockerSelectTab(win, DockerSubTab::Containers)),
                    button(text("Images").size(10))
                        .style(chip_btn(p, d.tab == DockerSubTab::Images))
                        .padding([2, 6])
                        .on_press(Message::DockerSelectTab(win, DockerSubTab::Images)),
                    space::horizontal(),
                    button(text("Ref").size(10))
                        .style(secondary_btn(p))
                        .padding([2, 6])
                        .on_press(Message::DockerRefresh(win)),
                ]
                .spacing(4)
                .align_y(iced::Center),
            ]
            .spacing(6)
            .padding(8);

            if let Some(unavail) = &d.unavailable {
                col = col.push(
                    container(
                        column![
                            text("Docker Daemon Unavailable").size(11).color(warn),
                            text(single_line_preview(unavail, 95)).size(10).color(muted),
                        ]
                        .spacing(3),
                    )
                    .width(Fill)
                    .padding(6)
                    .style(move |_| container::Style {
                        background: Some(surface.into()),
                        border: iced::Border {
                            color: warn,
                            width: 1.0,
                            radius: 4.0.into(),
                        },
                        ..Default::default()
                    }),
                );
            }
            if let Some(err) = &d.error {
                col = col.push(text(single_line_preview(err, 80)).size(10).color(red));
            }
            if let Some(note) = &d.notice {
                col = col.push(text(single_line_preview(note, 72)).size(10).color(green));
            }
            if d.loading {
                col = col.push(text("Refreshing Docker…").size(10).color(muted));
            }

            if let Some(target) = &d.confirm_remove {
                col = col.push(
                    container(
                        column![
                            text(format!(
                                "Remove container '{}'?",
                                single_line_preview(target, 22)
                            ))
                            .size(11)
                            .color(red),
                            row![
                                button(text("Remove").size(10))
                                    .style(danger_btn(p))
                                    .padding([2, 6])
                                    .on_press(Message::DockerConfirmRemove(win)),
                                button(text("Cancel").size(10))
                                    .style(secondary_btn(p))
                                    .padding([2, 6])
                                    .on_press(Message::DockerCancelRemove(win)),
                            ]
                            .spacing(4),
                        ]
                        .spacing(4),
                    )
                    .width(Fill)
                    .padding(6)
                    .style(move |_| container::Style {
                        background: Some(crust.into()),
                        border: iced::Border {
                            color: red,
                            width: 1.0,
                            radius: 4.0.into(),
                        },
                        ..Default::default()
                    }),
                );
            }

            if let (Some(target), Some(logs)) = (&d.logs_target, &d.logs_text) {
                let tail_lines: String = logs
                    .lines()
                    .rev()
                    .take(12)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<Vec<_>>()
                    .join("\n");
                col = col.push(
                    container(
                        column![
                            row![
                                text(format!("Logs: {}", single_line_preview(target, 18)))
                                    .size(10)
                                    .color(accent)
                                    .width(Fill),
                                button(text("×").size(10))
                                    .style(list_row_btn(p, false))
                                    .padding([0, 4])
                                    .on_press(Message::DockerCloseLogs(win)),
                            ],
                            text(if tail_lines.is_empty() {
                                "(no log output)".to_owned()
                            } else {
                                tail_lines
                            })
                            .font(Font::MONOSPACE)
                            .size(9)
                            .color(fg),
                        ]
                        .spacing(3),
                    )
                    .width(Fill)
                    .padding(6)
                    .style(move |_| container::Style {
                        background: Some(crust.into()),
                        border: iced::Border {
                            color: border,
                            width: 1.0,
                            radius: 4.0.into(),
                        },
                        ..Default::default()
                    }),
                );
            }

            match d.tab {
                DockerSubTab::Containers => {
                    if d.containers.is_empty() && d.unavailable.is_none() && !d.loading {
                        col = col.push(text("No Docker containers found.").size(11).color(muted));
                    } else {
                        for c in d.containers.iter().take(40) {
                            let st_color = if c.state.is_running() { green } else { muted };
                            let target = if c.name.is_empty() {
                                c.id.clone()
                            } else {
                                c.name.clone()
                            };
                            let mut card = column![
                                row![
                                    text(single_line_preview(&target, 18))
                                        .size(11)
                                        .color(fg)
                                        .width(Fill),
                                    text(c.state.label()).size(9).color(st_color),
                                ]
                                .align_y(iced::Center),
                                text(single_line_preview(&c.image, 28))
                                    .font(Font::MONOSPACE)
                                    .size(9)
                                    .color(muted),
                            ]
                            .spacing(2);

                            if !c.published_ports.is_empty() {
                                let mut pr = row![].spacing(4);
                                for pp in c.published_ports.iter().take(4) {
                                    pr = pr.push(
                                        button(text(format!(":{}", pp.host_port)).size(9))
                                            .style(secondary_btn(p))
                                            .padding([1, 4])
                                            .on_press(Message::OpenExternalUrl(
                                                win,
                                                pp.localhost_url.clone(),
                                            )),
                                    );
                                }
                                card = card.push(pr);
                            }

                            let mut acts = row![].spacing(3);
                            if c.state.is_running() {
                                acts = acts
                                    .push(
                                        button(text("Exec").size(10))
                                            .style(accent_pill_btn(p))
                                            .padding([2, 5])
                                            .on_press(Message::DockerExecContainer(
                                                win,
                                                target.clone(),
                                            )),
                                    )
                                    .push(
                                        button(text("Logs").size(10))
                                            .style(secondary_btn(p))
                                            .padding([2, 5])
                                            .on_press(Message::DockerFetchLogs(
                                                win,
                                                target.clone(),
                                            )),
                                    )
                                    .push(
                                        button(text("Restart").size(10))
                                            .style(secondary_btn(p))
                                            .padding([2, 4])
                                            .on_press(Message::DockerRunAction(
                                                win,
                                                target.clone(),
                                                DockerAction::Restart,
                                            )),
                                    )
                                    .push(
                                        button(text("Stop").size(10))
                                            .style(danger_btn(p))
                                            .padding([2, 5])
                                            .on_press(Message::DockerRunAction(
                                                win,
                                                target.clone(),
                                                DockerAction::Stop,
                                            )),
                                    );
                            } else {
                                acts = acts
                                    .push(
                                        button(text("Start").size(10))
                                            .style(accent_pill_btn(p))
                                            .padding([2, 5])
                                            .on_press(Message::DockerRunAction(
                                                win,
                                                target.clone(),
                                                DockerAction::Start,
                                            )),
                                    )
                                    .push(
                                        button(text("Logs").size(10))
                                            .style(secondary_btn(p))
                                            .padding([2, 5])
                                            .on_press(Message::DockerFetchLogs(
                                                win,
                                                target.clone(),
                                            )),
                                    )
                                    .push(
                                        button(text("Rm").size(10))
                                            .style(danger_btn(p))
                                            .padding([2, 5])
                                            .on_press(Message::DockerRequestRemove(
                                                win,
                                                target.clone(),
                                            )),
                                    );
                            }
                            card = card.push(acts);
                            col = col.push(container(card).width(Fill).padding([5, 6]).style(
                                move |_| container::Style {
                                    background: Some(surface.into()),
                                    border: iced::Border {
                                        radius: 4.0.into(),
                                        ..Default::default()
                                    },
                                    ..Default::default()
                                },
                            ));
                        }
                    }
                }
                DockerSubTab::Images => {
                    if d.images.is_empty() && d.unavailable.is_none() && !d.loading {
                        col = col.push(text("No Docker images found.").size(11).color(muted));
                    } else {
                        for img in d.images.iter().take(40) {
                            col = col.push(
                                container(
                                    column![
                                        text(single_line_preview(
                                            &format!("{}:{}", img.repository, img.tag),
                                            26
                                        ))
                                        .size(11)
                                        .color(fg),
                                        text(format!(
                                            "{} · {}",
                                            single_line_preview(&img.id, 12),
                                            img.size
                                        ))
                                        .font(Font::MONOSPACE)
                                        .size(9)
                                        .color(muted),
                                    ]
                                    .spacing(2),
                                )
                                .width(Fill)
                                .padding([4, 6])
                                .style(card_style(p)),
                            );
                        }
                    }
                }
            }
            styled_scroll(col, p).height(Fill).into()
        }
        "ports" => {
            let pt = data.ports;
            let mut col = column![
                row![
                    text(format!("{} listening", pt.listeners.len()))
                        .size(11)
                        .color(accent),
                    space::horizontal(),
                    button(text("Refresh").size(10))
                        .style(secondary_btn(p))
                        .padding([2, 6])
                        .on_press(Message::PortsRefresh(win)),
                ]
                .align_y(iced::Center),
            ]
            .spacing(6)
            .padding(8);

            if let Some(err) = &pt.error {
                col = col.push(text(single_line_preview(err, 80)).size(10).color(red));
            }
            if let Some(note) = &pt.notice {
                col = col.push(text(single_line_preview(note, 72)).size(10).color(green));
            }

            if let Some(pending) = &pt.confirm_stop {
                col = col.push(
                    container(
                        column![
                            text(format!(
                                "Stop {} (PID {}, :{})?",
                                single_line_preview(&pending.process, 14),
                                pending
                                    .pid
                                    .map_or_else(|| "?".to_owned(), |p| p.to_string()),
                                pending.port
                            ))
                            .size(10)
                            .color(red),
                            text("Identity & listening state rechecked before stop.")
                                .size(9)
                                .color(muted),
                            row![
                                button(text("Stop Process").size(10))
                                    .style(danger_btn(p))
                                    .padding([2, 6])
                                    .on_press(Message::PortsConfirmStop(win)),
                                button(text("Cancel").size(10))
                                    .style(secondary_btn(p))
                                    .padding([2, 6])
                                    .on_press(Message::PortsCancelStop(win)),
                            ]
                            .spacing(4),
                        ]
                        .spacing(3),
                    )
                    .width(Fill)
                    .padding(6)
                    .style(move |_| container::Style {
                        background: Some(crust.into()),
                        border: iced::Border {
                            color: red,
                            width: 1.0,
                            radius: 4.0.into(),
                        },
                        ..Default::default()
                    }),
                );
            }

            if !data.active_tunnels.is_empty() {
                col = col.push(
                    text(format!(
                        "Active SSH Tunnels ({})",
                        data.active_tunnels.len()
                    ))
                    .size(11)
                    .color(green),
                );
                for t in data.active_tunnels {
                    col = col.push(
                        container(
                            row![
                                column![
                                    text(single_line_preview(&t.tunnel.display_summary(), 26))
                                        .font(Font::MONOSPACE)
                                        .size(10)
                                        .color(green),
                                    text(format!("{} · PID {}", t.host_name, t.pid))
                                        .size(9)
                                        .color(muted),
                                ]
                                .spacing(1)
                                .width(Fill),
                                button(text("Stop").size(9))
                                    .style(danger_btn(p))
                                    .padding([2, 6])
                                    .on_press(Message::RemoteStopTunnel(win, t.tunnel.id.clone())),
                            ]
                            .spacing(4)
                            .align_y(iced::Center),
                        )
                        .width(Fill)
                        .padding([4, 6])
                        .style(move |_| container::Style {
                            background: Some(surface.into()),
                            border: iced::Border {
                                color: green,
                                width: 1.0,
                                radius: 4.0.into(),
                            },
                            ..Default::default()
                        }),
                    );
                }
            }

            if pt.listeners.is_empty() {
                col = col.push(
                    text("No listening TCP ports detected.")
                        .size(11)
                        .color(muted),
                );
            } else {
                for entry in pt.listeners.iter().take(60) {
                    let pid_label = entry
                        .pid
                        .map_or_else(|| "denied".to_owned(), |p| format!("PID {p}"));
                    let mut actions = row![
                        button(text("Open").size(9))
                            .style(secondary_btn(p))
                            .padding([1, 5])
                            .on_press(Message::OpenExternalUrl(win, entry.localhost_url.clone())),
                    ]
                    .spacing(3);
                    if entry.pid.is_some() {
                        actions = actions.push(
                            button(text("Stop").size(9))
                                .style(danger_btn(p))
                                .padding([1, 5])
                                .on_press(Message::PortsRequestStop(win, entry.clone())),
                        );
                    }
                    col = col.push(
                        container(
                            column![
                                row![
                                    text(format!(":{}", entry.port))
                                        .font(Font::MONOSPACE)
                                        .size(11)
                                        .color(accent),
                                    text(format!(" {}", single_line_preview(&entry.process, 14)))
                                        .size(11)
                                        .color(fg)
                                        .width(Fill),
                                    actions,
                                ]
                                .align_y(iced::Center),
                                text(format!(
                                    "{} ({}) · {}",
                                    entry.local_addr, entry.protocol, pid_label
                                ))
                                .font(Font::MONOSPACE)
                                .size(9)
                                .color(muted),
                            ]
                            .spacing(2),
                        )
                        .width(Fill)
                        .padding([4, 6])
                        .style(card_style(p)),
                    );
                }
            }
            styled_scroll(col, p).height(Fill).into()
        }
        "system" => {
            let sys = data.system;
            let mut col = column![
                row![
                    if sys.polling_active {
                        pill_badge("● Live · 1s", p.ansi[2])
                    } else {
                        pill_badge("Paused", p.muted())
                    },
                    space::horizontal(),
                    button(text("Refresh").size(10))
                        .style(secondary_btn(p))
                        .padding([3, 8])
                        .on_press(Message::SystemRefreshNow(win)),
                ]
                .align_y(iced::Center),
            ]
            .spacing(8)
            .padding(10);

            if let Some(s) = &sys.snapshot {
                let mem_pct = if s.mem_total_bytes > 0 {
                    (s.mem_used_bytes as f64 / s.mem_total_bytes as f64) * 100.0
                } else {
                    0.0
                };
                let temp_str = s
                    .cpu_temp_c
                    .map_or_else(|| "N/A".to_owned(), |t| format!("{t:.1}°C"));
                let cpu_col = usage_color(s.cpu_percent, &p);
                col = col.push(
                    container(
                        column![
                            row![
                                text("CPU").size(11).color(accent).width(Fill),
                                text(format!("{:.1}% ({} cores)", s.cpu_percent, s.cpu_cores))
                                    .font(Font::MONOSPACE)
                                    .size(10)
                                    .color(fg),
                            ],
                            progress_bar(s.cpu_percent / 100.0, cpu_col, p),
                            text(format!(
                                "Load {:.2} {:.2} {:.2} · Temp {temp_str}",
                                s.load_avg.0, s.load_avg.1, s.load_avg.2
                            ))
                            .font(Font::MONOSPACE)
                            .size(9)
                            .color(muted),
                            text(format!("Uptime {}", format_uptime(s.uptime_secs)))
                                .font(Font::MONOSPACE)
                                .size(9)
                                .color(muted),
                        ]
                        .spacing(4),
                    )
                    .width(Fill)
                    .padding([8, 10])
                    .style(card_style(p)),
                );

                let mem_col = usage_color(mem_pct as f32, &p);
                let mut mem_card = column![
                    row![
                        text("Memory").size(11).color(accent).width(Fill),
                        text(format!("{mem_pct:.0}%"))
                            .font(Font::MONOSPACE)
                            .size(10)
                            .color(fg),
                    ],
                    progress_bar((mem_pct / 100.0) as f32, mem_col, p),
                    text(format!(
                        "{} / {}",
                        format_bytes(s.mem_used_bytes),
                        format_bytes(s.mem_total_bytes)
                    ))
                    .font(Font::MONOSPACE)
                    .size(9)
                    .color(muted),
                    text(format!(
                        "Vet: {} · {:.1}% CPU",
                        format_bytes(s.app_rss_bytes),
                        s.app_cpu_percent
                    ))
                    .font(Font::MONOSPACE)
                    .size(9)
                    .color(green),
                ]
                .spacing(4);
                if s.swap_total_bytes > 0 {
                    mem_card = mem_card.push(
                        text(format!(
                            "Swap: {} / {}",
                            format_bytes(s.swap_used_bytes),
                            format_bytes(s.swap_total_bytes)
                        ))
                        .font(Font::MONOSPACE)
                        .size(9)
                        .color(muted),
                    );
                }
                col = col.push(
                    container(mem_card)
                        .width(Fill)
                        .padding([8, 10])
                        .style(card_style(p)),
                );

                col = col.push(
                    container(
                        column![
                            text("Network & Disk I/O").size(11).color(accent),
                            text(format!(
                                "Net ↓ {}  ↑ {}",
                                format_rate(s.net_rx_bytes_sec),
                                format_rate(s.net_tx_bytes_sec)
                            ))
                            .font(Font::MONOSPACE)
                            .size(9)
                            .color(fg),
                            text(format!(
                                "Disk R {}  W {}",
                                format_rate(s.disk_read_bytes_sec),
                                format_rate(s.disk_write_bytes_sec)
                            ))
                            .font(Font::MONOSPACE)
                            .size(9)
                            .color(muted),
                        ]
                        .spacing(3),
                    )
                    .width(Fill)
                    .padding([8, 10])
                    .style(card_style(p)),
                );

                let gpu_pct = s.gpu.as_ref().and_then(|g| g.utilization_percent);
                let gpu_line = match &s.gpu {
                    Some(g) => format!(
                        "{}: {}%",
                        single_line_preview(&g.name, 16),
                        g.utilization_percent
                            .map_or_else(|| "N/A".to_owned(), |u| format!("{u:.0}"))
                    ),
                    None => "GPU: not detected".to_owned(),
                };
                let bat_line = match &s.battery {
                    Some(b) => format!(
                        "Battery: {}% ({})",
                        b.percent,
                        if b.charging {
                            "Charging"
                        } else if b.ac_online {
                            "AC"
                        } else {
                            "Discharging"
                        }
                    ),
                    None => "Battery: AC / not present".to_owned(),
                };
                let mut sensors_col = column![
                    text("Sensors").size(11).color(accent),
                    text(gpu_line).font(Font::MONOSPACE).size(9).color(fg),
                ]
                .spacing(4);
                if let Some(pct) = gpu_pct {
                    sensors_col =
                        sensors_col.push(progress_bar(pct / 100.0, usage_color(pct, &p), p));
                }
                sensors_col =
                    sensors_col.push(text(bat_line).font(Font::MONOSPACE).size(9).color(muted));
                col = col.push(
                    container(sensors_col)
                        .width(Fill)
                        .padding([8, 10])
                        .style(card_style(p)),
                );

                col = col.push(text("Mounted Disks").size(11).color(accent));
                if s.mounts.is_empty() {
                    col = col.push(text("No physical mounts found.").size(10).color(muted));
                } else {
                    for m in s.mounts.iter().take(12) {
                        let disk_col = usage_color(m.used_percent, &p);
                        col = col.push(
                            container(
                                column![
                                    row![
                                        text(single_line_preview(&m.mount_point, 18))
                                            .font(Font::MONOSPACE)
                                            .size(10)
                                            .color(fg)
                                            .width(Fill),
                                        text(format!("{:.0}%", m.used_percent))
                                            .font(Font::MONOSPACE)
                                            .size(10)
                                            .color(to_iced(disk_col)),
                                    ],
                                    progress_bar(m.used_percent / 100.0, disk_col, p),
                                    text(format!(
                                        "{} ({}) · {}/{}",
                                        single_line_preview(&m.device, 14),
                                        m.fs_type,
                                        format_bytes(m.used_bytes),
                                        format_bytes(m.total_bytes)
                                    ))
                                    .font(Font::MONOSPACE)
                                    .size(9)
                                    .color(muted),
                                ]
                                .spacing(4),
                            )
                            .width(Fill)
                            .padding([7, 9])
                            .style(card_style(p)),
                        );
                    }
                }
            } else {
                col = col.push(text("Collecting system metrics…").size(11).color(muted));
            }
            styled_scroll(col, p).height(Fill).into()
        }
        _ => container(
            column![
                text(title).size(13).color(fg),
                text(subtitle).size(11).color(muted),
            ]
            .spacing(6),
        )
        .padding(10)
        .height(Fill)
        .into(),
    };

    let rail_divider = container(space::vertical())
        .width(Length::Fixed(1.0))
        .height(Fill)
        .style(move |_| container::Style {
            background: Some(border.into()),
            ..Default::default()
        });

    let header_divider = container(space::horizontal())
        .width(Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(border.into()),
            ..Default::default()
        });

    let panel_col = column![header, header_divider, panel_body]
        .width(Fill)
        .height(Fill);

    let outer_border = if sidebar_focused { accent } else { border };
    let edge_sep = container(space::vertical())
        .width(Length::Fixed(1.0))
        .height(Fill)
        .style(move |_| container::Style {
            background: Some(outer_border.into()),
            ..Default::default()
        });
    let outer_width = sidebar_width.clamp(200.0, 600.0);
    let inner_row = match settings.sidebar_placement {
        SidebarPlacement::Right => row![edge_sep, icon_rail, rail_divider, panel_col].height(Fill),
        SidebarPlacement::Left => row![icon_rail, rail_divider, panel_col, edge_sep].height(Fill),
    };
    container(inner_row)
        .width(Length::Fixed(outer_width))
        .height(Fill)
        .style(move |_| container::Style {
            background: Some(mantle.into()),
            ..Default::default()
        })
        .into()
}

pub fn view_diff_overlay<'a>(
    win: WindowId,
    diff: &'a GitDiff,
    repo_root: &'a std::path::Path,
    palette: &'a ThemePalette,
) -> Element<'a, Message> {
    let p = *palette;
    let border = to_iced(p.border());
    let accent = to_iced(p.accent);
    let fg = to_iced(p.foreground);
    let muted = to_iced(p.muted());
    let green = to_iced(p.ansi[2]);
    let red = to_iced(p.ansi[1]);

    let scope_label = if diff.untracked {
        "Untracked"
    } else if diff.staged {
        "Staged Diff"
    } else {
        "Working Tree"
    };
    let full_path = repo_root.join(&diff.path).to_string_lossy().into_owned();

    let mut hdr = row![
        pill_badge(scope_label, p.accent),
        text(diff.path.as_str())
            .font(Font::MONOSPACE)
            .size(13)
            .color(fg),
        pill_badge(format!("+{}", diff.added), p.ansi[2]),
        pill_badge(format!("-{}", diff.removed), p.ansi[1]),
        space::horizontal(),
    ]
    .spacing(8)
    .align_y(iced::Center);

    if !diff.untracked {
        let toggle_label = if diff.staged {
            "Working Tree"
        } else {
            "Staged"
        };
        hdr = hdr.push(
            button(text(toggle_label).size(11))
                .style(secondary_btn(p))
                .padding([4, 9])
                .on_press(Message::GitOpenDiff {
                    window: win,
                    path: diff.path.clone(),
                    staged: !diff.staged,
                    untracked: false,
                }),
        );
    }
    hdr = hdr.push(
        button(text("Split").size(11))
            .style(secondary_btn(p))
            .padding([4, 9])
            .on_press(Message::PromoteDiffOverlay(win, PreviewOpenMode::Split)),
    );
    hdr = hdr.push(
        button(text("Tab").size(11))
            .style(secondary_btn(p))
            .padding([4, 9])
            .on_press(Message::PromoteDiffOverlay(win, PreviewOpenMode::Tab)),
    );
    hdr = hdr.push(
        button(text("Window").size(11))
            .style(secondary_btn(p))
            .padding([4, 9])
            .on_press(Message::PromoteDiffOverlay(win, PreviewOpenMode::Window)),
    );
    hdr = hdr.push(
        button(text("Open File").size(11))
            .style(accent_pill_btn(p))
            .padding([4, 9])
            .on_press(Message::OpenWorkspaceFile(win, full_path)),
    );
    hdr = hdr.push(
        button(
            row![text("Close").size(11), kbd_badge("Esc", p)]
                .spacing(5)
                .align_y(iced::Center),
        )
        .style(ghost_btn(p))
        .padding([3, 8])
        .on_press(Message::GitCloseDiff(win)),
    );

    let mut body = column![].spacing(1).padding(12);
    if diff.lines.is_empty() {
        body = body.push(
            text("No diff output for this scope.")
                .font(Font::MONOSPACE)
                .size(12)
                .color(muted),
        );
    } else {
        for (line_idx, line) in diff.lines.iter().take(400).enumerate() {
            let (color, line_bg) = match line.kind {
                DiffLineKind::Added => (green, Some(to_iced_alpha(p.ansi[2], 0.09).into())),
                DiffLineKind::Removed => (red, Some(to_iced_alpha(p.ansi[1], 0.09).into())),
                DiffLineKind::Hunk => (accent, Some(to_iced_alpha(p.accent, 0.08).into())),
                DiffLineKind::Header => (muted, None),
                DiffLineKind::Context => (fg, None),
            };
            let hunk_match = if line.kind == DiffLineKind::Hunk && !diff.untracked {
                diff.hunks.iter().find(|h| h.start_line == line_idx)
            } else {
                None
            };
            let content: Element<'_, Message> = if let Some(hunk) = hunk_match {
                let mut hrow = row![
                    text(line.text.as_str())
                        .font(Font::MONOSPACE)
                        .size(12)
                        .color(color)
                        .width(Fill),
                ]
                .spacing(6)
                .align_y(iced::Center);
                if diff.staged {
                    hrow = hrow.push(
                        button(text("Unstage Hunk").size(10))
                            .style(secondary_btn(p))
                            .padding([2, 7])
                            .on_press(Message::GitUnstageHunk(win, hunk.index)),
                    );
                } else {
                    hrow = hrow
                        .push(
                            button(text("Stage Hunk").size(10))
                                .style(accent_pill_btn(p))
                                .padding([2, 7])
                                .on_press(Message::GitStageHunk(win, hunk.index)),
                        )
                        .push(
                            button(text("Discard Hunk").size(10).color(red))
                                .style(secondary_btn(p))
                                .padding([2, 7])
                                .on_press(Message::GitDiscardHunk(win, hunk.index)),
                        );
                }
                hrow.into()
            } else {
                text(line.text.as_str())
                    .font(Font::MONOSPACE)
                    .size(12)
                    .color(color)
                    .into()
            };
            body = body.push(
                container(content)
                    .width(Fill)
                    .padding([1, 6])
                    .style(move |_| container::Style {
                        background: line_bg,
                        ..Default::default()
                    }),
            );
        }
        if diff.lines.len() > 400 || diff.truncated {
            body = body.push(text("… diff output truncated …").size(11).color(muted));
        }
    }

    let card = mouse_area(
        container(column![
            container(hdr).width(Fill).padding([10, 14]),
            container(space::horizontal())
                .width(Fill)
                .height(1)
                .style(move |_| container::Style {
                    background: Some(border.into()),
                    ..Default::default()
                }),
            styled_scroll(body, p).height(Fill).width(Fill),
        ])
        .width(Fill)
        .height(Fill)
        .style(modal_card_style(p)),
    );

    mouse_area(
        container(card)
            .width(Fill)
            .height(Fill)
            .padding(24)
            .style(backdrop_style(p)),
    )
    .on_press(Message::GitCloseDiff(win))
    .into()
}

pub fn view_preview_modal<'a>(
    win: WindowId,
    modal: &'a PreviewModalState,
    palette: &'a ThemePalette,
) -> Element<'a, Message> {
    let p = *palette;
    let border = to_iced(p.border());
    let fg = to_iced(p.foreground);
    let muted = to_iced(p.muted());

    let hdr = row![
        pill_badge(modal.kind.as_str(), p.accent),
        text(modal.title.as_str())
            .font(Font::MONOSPACE)
            .size(13)
            .color(fg),
        space::horizontal(),
        button(text("Split").size(11))
            .style(secondary_btn(p))
            .padding([4, 9])
            .on_press(Message::PromotePreviewModal(win, PreviewOpenMode::Split)),
        button(text("Tab").size(11))
            .style(secondary_btn(p))
            .padding([4, 9])
            .on_press(Message::PromotePreviewModal(win, PreviewOpenMode::Tab)),
        button(text("Window").size(11))
            .style(secondary_btn(p))
            .padding([4, 9])
            .on_press(Message::PromotePreviewModal(win, PreviewOpenMode::Window)),
        button(text("Copy").size(11))
            .style(accent_pill_btn(p))
            .padding([4, 9])
            .on_press(Message::CopyPreviewModal(win)),
        button(
            row![text("Close").size(11), kbd_badge("Esc", p)]
                .spacing(5)
                .align_y(iced::Center),
        )
        .style(ghost_btn(p))
        .padding([3, 8])
        .on_press(Message::ClosePreviewModal(win)),
    ]
    .spacing(8)
    .align_y(iced::Center);

    let mut body = column![].spacing(4).padding(14);
    if modal.content.is_empty() {
        body = body.push(text("(empty)").font(Font::MONOSPACE).size(12).color(muted));
    } else {
        body = body.push(
            text(modal.content.as_str())
                .font(Font::MONOSPACE)
                .size(12)
                .color(fg),
        );
    }
    if modal.truncated {
        body = body.push(text("… preview truncated …").size(11).color(muted));
    }

    let card = mouse_area(
        container(column![
            container(hdr).width(Fill).padding([10, 14]),
            container(space::horizontal())
                .width(Fill)
                .height(1)
                .style(move |_| container::Style {
                    background: Some(border.into()),
                    ..Default::default()
                }),
            styled_scroll(body, p).height(Fill).width(Fill),
        ])
        .width(Fill)
        .height(Fill)
        .style(modal_card_style(p)),
    );

    mouse_area(
        container(card)
            .width(Fill)
            .height(Fill)
            .padding(28)
            .style(backdrop_style(p)),
    )
    .on_press(Message::ClosePreviewModal(win))
    .into()
}

#[derive(Clone, Debug)]
pub struct PreviewModalState {
    pub kind: String,
    pub title: String,
    pub content: String,
    pub truncated: bool,
}

#[derive(Clone, Debug, Default)]
pub struct UpdateUiState {
    pub install_summary: String,
    pub status: Option<String>,
    pub staged_version: Option<String>,
    pub release_notes: Option<String>,
    pub error: Option<String>,
    pub restart_blocked_dirty: bool,
}

pub fn view_help_overlay<'a>(
    win: WindowId,
    kind: HelpOverlay,
    palette: &'a ThemePalette,
    theme_id: &str,
    config_path: &str,
    state_path: &str,
    update: &'a UpdateUiState,
) -> Element<'a, Message> {
    let p = *palette;
    let accent = to_iced(p.accent);
    let fg = to_iced(p.foreground);
    let muted = to_iced(p.muted());

    let close_btn = button(
        row![text("Close").size(11), kbd_badge("Esc", p)]
            .spacing(5)
            .align_y(iced::Center),
    )
    .style(ghost_btn(p))
    .padding([3, 8])
    .on_press(Message::CloseHelpOverlay(win));

    let inner: Element<'_, Message> = match kind {
        HelpOverlay::Welcome => column![
            row![
                app_icon(36.0),
                column![
                    text(format!("Welcome to {WINDOW_TITLE}"))
                        .size(19)
                        .color(fg),
                    text("Native Linux terminal & developer workspace built in Rust.")
                        .size(12)
                        .color(muted),
                ]
                .spacing(2),
                space::horizontal(),
                close_btn,
            ]
            .spacing(12)
            .align_y(iced::Center),
            container(
                column![
                    shortcut_row(
                        "Ctrl+Shift+P",
                        "Command Palette (actions, themes, workspaces, profiles, snippets)",
                        p
                    ),
                    shortcut_row("Ctrl+P", "Quick Open File (fuzzy lookup + → completion)", p),
                    shortcut_row(
                        "Ctrl+,",
                        "Settings, 20 Palettes, Custom Theme Editor & Keybindings",
                        p
                    ),
                    shortcut_row(
                        "Ctrl+B",
                        "Toggle 12-Panel Sidebar (Workspace, Git, Docker, Ports, System, SSH)",
                        p
                    ),
                    shortcut_row(
                        "Ctrl+Shift+T / H / K",
                        "New Tab / Split Horizontal / Split Vertical",
                        p
                    ),
                    shortcut_row(
                        "Ctrl+Shift+D / M",
                        "Detach Pane / Detach Live Workspace to New Window",
                        p
                    ),
                    shortcut_row(
                        "Click / Ctrl+Click",
                        "Open file path (with spaces/:line:col) or safe http(s) URL",
                        p
                    ),
                    shortcut_row("Ctrl+Shift+F", "Toggle Full Screen", p),
                ]
                .spacing(8)
            )
            .width(Fill)
            .padding(14)
            .style(card_style(p)),
            row![
                button(text("Open Settings").size(12))
                    .style(primary_btn(p))
                    .padding([6, 14])
                    .on_press(Message::ToggleSettings(win)),
                button(text("Toggle Sidebar").size(12))
                    .style(secondary_btn(p))
                    .padding([6, 12])
                    .on_press(Message::ToggleSidebar),
                button(text("About").size(12))
                    .style(secondary_btn(p))
                    .padding([6, 12])
                    .on_press(Message::ShowHelpOverlay(win, HelpOverlay::About)),
            ]
            .spacing(10),
        ]
        .spacing(14)
        .into(),
        HelpOverlay::About => column![
            row![
                app_icon(36.0),
                column![
                    row![
                        text(format!("About {WINDOW_TITLE}")).size(19).color(fg),
                        pill_badge(format!("v{}", env!("CARGO_PKG_VERSION")), p.accent),
                    ]
                    .spacing(8)
                    .align_y(iced::Center),
                    text(APP_ID).font(Font::MONOSPACE).size(11).color(muted),
                ]
                .spacing(2),
                space::horizontal(),
                close_btn,
            ]
            .spacing(12)
            .align_y(iced::Center),
            container(
                column![
                    info_row("Active Theme", theme_id, muted, fg),
                    info_row("Config File", config_path, muted, fg),
                    info_row("State & Logs", state_path, muted, fg),
                    info_row("Updates", &update.install_summary, muted, fg),
                    info_row(
                        "Licence",
                        "MIT (bundled SQLite is Public Domain)",
                        muted,
                        fg
                    ),
                ]
                .spacing(7)
            )
            .width(Fill)
            .padding(14)
            .style(card_style(p)),
            if let Some(err) = &update.error {
                text(err.clone()).size(12).color(to_iced(p.ansi[1]))
            } else if let Some(st) = &update.status {
                text(st.clone()).size(12).color(to_iced(p.ansi[2]))
            } else {
                text("Local development preview · no automatic network updates.")
                    .size(11)
                    .color(muted)
            },
            if let Some(notes) = &update.release_notes {
                text(format!("Release notes: {}", single_line_preview(notes, 90)))
                    .size(11)
                    .color(fg)
            } else {
                text("").size(1)
            },
            if update.restart_blocked_dirty {
                row![
                    text("Unsaved editors open — save or close them before restarting.")
                        .size(11)
                        .color(to_iced(p.ansi[3]))
                        .width(Fill),
                    button(text("Cancel Restart").size(11))
                        .style(secondary_btn(p))
                        .padding([4, 10])
                        .on_press(Message::CancelUpdateRestart(win)),
                ]
                .spacing(8)
                .align_y(iced::Center)
            } else if let Some(ver) = &update.staged_version {
                row![
                    button(text(format!("Restart to Apply {ver}")).size(12))
                        .style(primary_btn(p))
                        .padding([6, 12])
                        .on_press(Message::RequestUpdateRestart(win)),
                ]
                .spacing(8)
            } else {
                row![].spacing(0)
            },
            row![
                button(text("Check for Updates").size(12))
                    .style(secondary_btn(p))
                    .padding([6, 12])
                    .on_press(Message::CheckForUpdates(win)),
                button(text("Welcome Guide").size(12))
                    .style(secondary_btn(p))
                    .padding([6, 12])
                    .on_press(Message::ShowHelpOverlay(win, HelpOverlay::Welcome)),
                space::horizontal(),
                button(text("Done").size(12))
                    .style(primary_btn(p))
                    .padding([6, 16])
                    .on_press(Message::CloseHelpOverlay(win)),
            ]
            .spacing(10),
        ]
        .spacing(12)
        .into(),
    };

    let _ = accent;
    let card = mouse_area(
        container(inner)
            .width(640)
            .padding(22)
            .style(modal_card_style(p)),
    );

    mouse_area(
        container(card)
            .width(Fill)
            .height(Fill)
            .center(Fill)
            .style(backdrop_style(p)),
    )
    .on_press(Message::CloseHelpOverlay(win))
    .into()
}

fn shortcut_row<'a>(keys: &'a str, desc: &'a str, palette: ThemePalette) -> Element<'a, Message> {
    row![
        container(kbd_badge(keys, palette)).width(185),
        text(desc).size(12).color(to_iced(palette.foreground)),
    ]
    .spacing(10)
    .align_y(iced::Center)
    .into()
}

fn push_search_group<'a>(
    mut col: iced::widget::Column<'a, Message>,
    win: WindowId,
    group: &'a vet_workspace::FileSearchGroup,
    surface: iced::Color,
    accent: iced::Color,
    fg: iced::Color,
    muted: iced::Color,
) -> iced::widget::Column<'a, Message> {
    let mut card = column![
        text(single_line_preview(&group.rel_path, 28))
            .font(Font::MONOSPACE)
            .size(10)
            .color(accent),
    ]
    .spacing(2);
    for m in group.matches.iter().take(8) {
        card = card.push(
            button(
                row![
                    text(format!("{}:{}", m.line, m.col))
                        .font(Font::MONOSPACE)
                        .size(10)
                        .color(muted),
                    text(single_line_preview(&m.line_text, 22))
                        .font(Font::MONOSPACE)
                        .size(10)
                        .color(fg),
                ]
                .spacing(5),
            )
            .style(button::text)
            .width(Fill)
            .padding([1, 2])
            .on_press(Message::OpenSearchMatch {
                window: win,
                path: group.path.clone(),
                line: m.line,
                col: m.col,
            }),
        );
    }
    col = col.push(
        container(card)
            .width(Fill)
            .padding([4, 6])
            .style(move |_| container::Style {
                background: Some(surface.into()),
                border: iced::Border {
                    color: iced::Color { a: 0.45, ..muted },
                    width: 1.0,
                    radius: 7.0.into(),
                },
                ..Default::default()
            }),
    );
    col
}

fn info_row<'a>(
    label: &'a str,
    value: &str,
    muted: iced::Color,
    fg: iced::Color,
) -> Element<'a, Message> {
    row![
        text(label).size(12).color(muted).width(120),
        text(value.to_owned())
            .font(Font::MONOSPACE)
            .size(12)
            .color(fg),
    ]
    .spacing(10)
    .align_y(iced::Center)
    .into()
}

/// Floating, cursor-positioned native context menu layered over the active window.
#[allow(clippy::too_many_arguments)]
pub fn view_context_menu<'a>(
    win: WindowId,
    menu: ContextMenuState,
    window_size: iced::Size,
    tab_bar_position: TabBarPosition,
    sidebar_placement: SidebarPlacement,
    can_extract: bool,
    palette: &'a ThemePalette,
) -> Element<'a, Message> {
    let p = *palette;
    let mantle = to_iced(p.mantle());
    let surface = to_iced(p.surface());
    let border = to_iced(p.border().blend(p.accent, 0.35));
    let sep_color = to_iced_alpha(p.border(), 0.70);
    let fg = to_iced(p.foreground);
    let muted = to_iced(p.muted());
    let accent = to_iced(p.accent);
    let red = to_iced(p.ansi[1]);

    let sep = || -> Element<'a, Message> {
        container(space::horizontal())
            .width(Fill)
            .height(Length::Fixed(1.0))
            .style(move |_| container::Style {
                background: Some(sep_color.into()),
                ..Default::default()
            })
            .into()
    };

    let item_btn = |label: &'a str,
                    shortcut: Option<&'a str>,
                    checked: Option<bool>,
                    danger: bool,
                    action: Message|
     -> Element<'a, Message> {
        let mut r = row![].spacing(8).align_y(iced::Center);
        if let Some(is_checked) = checked {
            r = r.push(
                text(if is_checked { "✓" } else { "" })
                    .size(11)
                    .color(accent)
                    .width(Length::Fixed(14.0)),
            );
        }
        r = r.push(
            text(label)
                .size(12)
                .color(if danger { red } else { fg })
                .wrapping(iced::advanced::text::Wrapping::None),
        );
        r = r.push(space::horizontal());
        if let Some(sc) = shortcut {
            r = r.push(
                text(sc)
                    .font(Font::MONOSPACE)
                    .size(10)
                    .color(muted)
                    .wrapping(iced::advanced::text::Wrapping::None),
            );
        }
        button(r)
            .width(Fill)
            .padding([6, 10])
            .style(move |_, status| {
                let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                let bg = if hovered {
                    if danger {
                        Some(to_iced_alpha(p.ansi[1], 0.16).into())
                    } else {
                        Some(surface.into())
                    }
                } else {
                    None
                };
                button::Style {
                    background: bg,
                    text_color: if danger { red } else { fg },
                    border: iced::Border {
                        radius: 5.0.into(),
                        ..Default::default()
                    },
                    shadow: iced::Shadow::default(),
                    snap: true,
                }
            })
            .on_press(Message::ContextMenuAction(win, Box::new(action)))
            .into()
    };

    let mut items = column![].spacing(2).width(Fill);
    let mut approx_height: f32 = 16.0;

    match menu.kind {
        ContextMenuKind::TabBar { tab } => {
            items = items.push(item_btn(
                "New Tab",
                Some("Ctrl+Shift+T"),
                None,
                false,
                Message::NewTab(win),
            ));
            approx_height += 30.0;
            if let Some(tid) = tab {
                items = items
                    .push(item_btn(
                        "Rename Tab",
                        None,
                        None,
                        false,
                        Message::StartRenameTab(win, tid),
                    ))
                    .push(item_btn(
                        "Detach Tab",
                        Some("Ctrl+Alt+T"),
                        None,
                        false,
                        Message::DetachTabById(win, tid),
                    ))
                    .push(item_btn(
                        "Close Tab",
                        Some("Ctrl+Shift+W"),
                        None,
                        true,
                        Message::CloseTab(win, tid),
                    ));
                approx_height += 90.0;
            }
            items = items
                .push(sep())
                .push(container(text("Tab Bar Position").size(10).color(muted)).padding([4, 10]))
                .push(item_btn(
                    "Top",
                    None,
                    Some(tab_bar_position == TabBarPosition::Top),
                    false,
                    Message::SetTabBarPosition(TabBarPosition::Top),
                ))
                .push(item_btn(
                    "Left",
                    None,
                    Some(tab_bar_position == TabBarPosition::Left),
                    false,
                    Message::SetTabBarPosition(TabBarPosition::Left),
                ))
                .push(item_btn(
                    "Right",
                    None,
                    Some(tab_bar_position == TabBarPosition::Right),
                    false,
                    Message::SetTabBarPosition(TabBarPosition::Right),
                ));
            approx_height += 116.0;
        }
        ContextMenuKind::Terminal { session, .. } => {
            items = items
                .push(item_btn(
                    "Copy",
                    Some("Ctrl+Shift+C"),
                    None,
                    false,
                    Message::ContextCopyTerminal(win, session),
                ))
                .push(item_btn(
                    "Paste",
                    Some("Ctrl+Shift+V"),
                    None,
                    false,
                    Message::ContextPaste(win),
                ))
                .push(item_btn(
                    "Find",
                    Some("Ctrl+F"),
                    None,
                    false,
                    Message::Find(win),
                ))
                .push(item_btn(
                    "Clear Screen",
                    Some("Ctrl+L"),
                    None,
                    false,
                    Message::ContextClearTerminal(win, session),
                ))
                .push(item_btn(
                    "Toggle Broadcast Input",
                    Some("Ctrl+Shift+B"),
                    None,
                    false,
                    Message::ToggleBroadcastInput(win),
                ))
                .push(item_btn(
                    "Copy Last Command Output",
                    Some("Ctrl+Shift+Y"),
                    None,
                    false,
                    Message::CopyLastCommandOutput(win),
                ));
            approx_height += 180.0;
        }
        ContextMenuKind::Editor { doc, .. } => {
            items = items
                .push(item_btn(
                    "Save File",
                    Some("Ctrl+S"),
                    None,
                    false,
                    Message::SaveDocument(win, doc),
                ))
                .push(item_btn(
                    "Copy",
                    Some("Ctrl+C"),
                    None,
                    false,
                    Message::ContextCopyEditor(win, doc),
                ))
                .push(item_btn(
                    "Paste",
                    Some("Ctrl+V"),
                    None,
                    false,
                    Message::ContextPaste(win),
                ))
                .push(item_btn(
                    "Find & Replace",
                    Some("Ctrl+H"),
                    None,
                    false,
                    Message::ReplacePrompt(win),
                ))
                .push(item_btn(
                    "Go to Line…",
                    Some("Ctrl+G"),
                    None,
                    false,
                    Message::GoToLinePrompt(win),
                ))
                .push(item_btn(
                    "Toggle Word Wrap",
                    Some("Alt+Z"),
                    None,
                    false,
                    Message::ToggleEditorWordWrap,
                ));
            approx_height += 180.0;
        }
        ContextMenuKind::Sidebar => {
            items = items
                .push(container(text("Sidebar Position").size(10).color(muted)).padding([4, 10]))
                .push(item_btn(
                    "Left",
                    None,
                    Some(sidebar_placement == SidebarPlacement::Left),
                    false,
                    Message::SetSidebarPlacement(SidebarPlacement::Left),
                ))
                .push(item_btn(
                    "Right",
                    None,
                    Some(sidebar_placement == SidebarPlacement::Right),
                    false,
                    Message::SetSidebarPlacement(SidebarPlacement::Right),
                ))
                .push(sep())
                .push(item_btn(
                    "Hide Sidebar",
                    Some("Ctrl+B"),
                    None,
                    false,
                    Message::ToggleSidebar,
                ));
            approx_height += 116.0;
        }
    }

    if let ContextMenuKind::Terminal { pane, .. } | ContextMenuKind::Editor { pane, .. } = menu.kind
    {
        let terminal = matches!(menu.kind, ContextMenuKind::Terminal { .. });
        items = items
            .push(sep())
            .push(item_btn(
                "Split Horizontal",
                terminal.then_some("Ctrl+Shift+H"),
                None,
                false,
                Message::SplitPane {
                    window: win,
                    target: pane,
                    direction: SplitDirection::Horizontal,
                },
            ))
            .push(item_btn(
                "Split Vertical",
                terminal.then_some("Ctrl+Shift+K"),
                None,
                false,
                Message::SplitPane {
                    window: win,
                    target: pane,
                    direction: SplitDirection::Vertical,
                },
            ));
        approx_height += 72.0;
        if can_extract {
            items = items.push(item_btn(
                "Extract to Tab",
                terminal.then_some("Ctrl+Shift+X"),
                None,
                false,
                Message::ExtractPane(win, pane),
            ));
            approx_height += 30.0;
        }
        items = items
            .push(item_btn(
                "Detach Pane",
                terminal.then_some("Ctrl+Shift+D"),
                None,
                false,
                Message::Detach {
                    window: win,
                    scope: TransferScope::Pane(pane),
                    staged: false,
                },
            ))
            .push(sep())
            .push(item_btn(
                "Close Pane",
                None,
                None,
                true,
                Message::ClosePane(win, pane),
            ));
        approx_height += 68.0;
    }

    let menu_w = 232.0f32;
    let max_x = (window_size.width - menu_w - 8.0).max(8.0);
    let max_y = (window_size.height - approx_height - 8.0).max(8.0);
    let left = menu.pos.x.clamp(8.0, max_x);
    let top = menu.pos.y.clamp(8.0, max_y);

    let card = mouse_area(
        container(items)
            .width(Length::Fixed(menu_w))
            .padding(5)
            .style(move |_| container::Style {
                background: Some(mantle.into()),
                border: iced::Border {
                    color: border,
                    width: 1.0,
                    radius: 8.0.into(),
                },
                shadow: iced::Shadow::default(),
                ..Default::default()
            }),
    );

    mouse_area(
        container(card)
            .width(Fill)
            .height(Fill)
            .padding(iced::Padding {
                top,
                left,
                right: 0.0,
                bottom: 0.0,
            }),
    )
    .on_press(Message::CloseContextMenu(win))
    .on_right_press(Message::CloseContextMenu(win))
    .into()
}
