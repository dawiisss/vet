use iced::{
    Border, Color, Element, Event, Font, Length, Point, Rectangle, Renderer, Size, Theme,
    advanced::{
        Clipboard, Layout, Renderer as _, Shell, Widget, layout, overlay, renderer,
        text::{self, Renderer as _},
        widget::{Tree, tree},
    },
    alignment, mouse,
};
use std::time::{Duration, Instant};

const DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(350);
const DRAG_THRESHOLD_PX: f32 = 6.0;
const SPLIT_EDGE_RATIO: f32 = 0.22;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitDropZone {
    Left,
    Right,
    Bottom,
}

impl SplitDropZone {
    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "Split Left",
            Self::Right => "Split Right",
            Self::Bottom => "Split Down",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropEdge {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Default)]
struct DragTileState {
    last_click: Option<Instant>,
}

/// Interactive wrapper for tabs and sidebar icons that supports single-click,
/// optional double-click (inline rename), and pointer drag-and-drop reordering.
pub struct DragTile<'a, Message> {
    content: Element<'a, Message>,
    width: Length,
    height: Length,
    border: Border,
    on_press: Option<Box<dyn Fn(Point) -> Message + 'a>>,
    on_right_press: Option<Box<dyn Fn(Point) -> Message + 'a>>,
    on_double_click: Option<Message>,
    drag_start: Option<Point>,
    is_drag_source: bool,
    on_drag_hover: Option<Box<dyn Fn(Point) -> Message + 'a>>,
    on_drag_end: Option<Message>,
    hover_bg: Option<Color>,
    drop_indicator: Option<(DropEdge, Color)>,
    dimmed_bg: Option<Color>,
}

impl<'a, Message> DragTile<'a, Message> {
    pub fn new(content: impl Into<Element<'a, Message>>) -> Self {
        Self {
            content: content.into(),
            width: Length::Fill,
            height: Length::Fill,
            border: Border::default(),
            on_press: None,
            on_right_press: None,
            on_double_click: None,
            drag_start: None,
            is_drag_source: false,
            on_drag_hover: None,
            on_drag_end: None,
            hover_bg: None,
            drop_indicator: None,
            dimmed_bg: None,
        }
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = height.into();
        self
    }

    pub fn border(mut self, border: Border) -> Self {
        self.border = border;
        self
    }

    pub fn on_press(mut self, f: impl Fn(Point) -> Message + 'a) -> Self {
        self.on_press = Some(Box::new(f));
        self
    }

    pub fn on_right_press(mut self, f: impl Fn(Point) -> Message + 'a) -> Self {
        self.on_right_press = Some(Box::new(f));
        self
    }

    pub fn on_double_click(mut self, msg: Message) -> Self {
        self.on_double_click = Some(msg);
        self
    }

    pub fn drag_context(
        mut self,
        drag_start: Option<Point>,
        is_drag_source: bool,
        on_drag_hover: impl Fn(Point) -> Message + 'a,
        on_drag_end: Message,
    ) -> Self {
        self.drag_start = drag_start;
        self.is_drag_source = is_drag_source;
        self.on_drag_hover = Some(Box::new(on_drag_hover));
        self.on_drag_end = Some(on_drag_end);
        self
    }

    pub fn hover_bg(mut self, color: Option<Color>) -> Self {
        self.hover_bg = color;
        self
    }

    pub fn drop_indicator(mut self, indicator: Option<(DropEdge, Color)>) -> Self {
        self.drop_indicator = indicator;
        self
    }

    pub fn dimmed(mut self, veil: Option<Color>) -> Self {
        self.dimmed_bg = veil;
        self
    }
}

impl<'a, Message: Clone + 'a> Widget<Message, Theme, Renderer> for DragTile<'a, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<DragTileState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(DragTileState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, self.height)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let limits = limits.width(self.width).height(self.height);
        let child = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, &limits);
        let size = limits.resolve(self.width, self.height, child.size());
        layout::Node::with_children(size, vec![child])
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<DragTileState>();
        let bounds = layout.bounds();

        if let Event::Mouse(mouse_event) = event {
            match mouse_event {
                mouse::Event::ButtonPressed(mouse::Button::Left) => {
                    if let Some(pos) = cursor.position_over(bounds) {
                        let now = Instant::now();
                        if let Some(dbl) = &self.on_double_click
                            && state
                                .last_click
                                .is_some_and(|prev| now.duration_since(prev) <= DOUBLE_CLICK_WINDOW)
                        {
                            state.last_click = None;
                            shell.publish(dbl.clone());
                            shell.capture_event();
                            return;
                        }
                        if let Some(on_press) = &self.on_press {
                            state.last_click = Some(now);
                            shell.publish(on_press(pos));
                            shell.capture_event();
                            return;
                        }
                    }
                }
                mouse::Event::ButtonPressed(mouse::Button::Right) => {
                    if let Some(pos) = cursor.position_over(bounds)
                        && let Some(on_right) = &self.on_right_press
                    {
                        shell.publish(on_right(pos));
                        shell.capture_event();
                        return;
                    }
                }
                mouse::Event::CursorMoved { .. } => {
                    if let Some(start) = self.drag_start
                        && let Some(pos) = cursor.position_over(bounds)
                        && start.distance(pos) >= DRAG_THRESHOLD_PX
                        && let Some(on_hover) = &self.on_drag_hover
                    {
                        shell.publish(on_hover(pos));
                    }
                }
                mouse::Event::ButtonReleased(mouse::Button::Left) => {
                    if self.is_drag_source
                        && let Some(end_msg) = &self.on_drag_end
                    {
                        shell.publish(end_msg.clone());
                        shell.capture_event();
                        return;
                    }
                }
                _ => {}
            }
        }

        if let Some(child_layout) = layout.children().next() {
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                event,
                child_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let bounds = layout.bounds();
        if self.drag_start.is_some() && (self.is_drag_source || cursor.is_over(bounds)) {
            return mouse::Interaction::Grabbing;
        }
        if cursor.is_over(bounds) && self.on_press.is_some() {
            return mouse::Interaction::Pointer;
        }
        if let Some(child_layout) = layout.children().next() {
            return self.content.as_widget().mouse_interaction(
                &tree.children[0],
                child_layout,
                cursor,
                viewport,
                renderer,
            );
        }
        mouse::Interaction::default()
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        if let Some(bg) = self.hover_bg
            && self.drag_start.is_none()
            && cursor.is_over(bounds)
        {
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: self.border,
                    ..Default::default()
                },
                bg,
            );
        }
        if let Some(child_layout) = layout.children().next() {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                child_layout,
                cursor,
                viewport,
            );
        }
        if let Some(veil) = self.dimmed_bg {
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: self.border,
                    ..Default::default()
                },
                veil,
            );
        }
        if let Some((edge, color)) = self.drop_indicator {
            let bar = match edge {
                DropEdge::Left => Rectangle {
                    x: bounds.x,
                    y: bounds.y,
                    width: 2.0,
                    height: bounds.height,
                },
                DropEdge::Right => Rectangle {
                    x: bounds.x + bounds.width - 2.0,
                    y: bounds.y,
                    width: 2.0,
                    height: bounds.height,
                },
                DropEdge::Top => Rectangle {
                    x: bounds.x,
                    y: bounds.y,
                    width: bounds.width,
                    height: 2.0,
                },
                DropEdge::Bottom => Rectangle {
                    x: bounds.x,
                    y: bounds.y + bounds.height - 2.0,
                    width: bounds.width,
                    height: 2.0,
                },
            };
            renderer.fill_quad(
                renderer::Quad {
                    bounds: bar,
                    ..Default::default()
                },
                color,
            );
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: iced::Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let child_layout = layout.children().next()?;
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            child_layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: Clone + 'a> From<DragTile<'a, Message>> for Element<'a, Message> {
    fn from(tile: DragTile<'a, Message>) -> Self {
        Element::new(tile)
    }
}

/// Workspace wrapper that detects tab drags onto the left, right, or bottom edge
/// to create a live split view, drawing a translucent drop-zone preview above panes.
pub struct SplitDropTarget<'a, Message> {
    content: Element<'a, Message>,
    any_tab_drag: bool,
    drag_is_active: bool,
    can_split: bool,
    current_zone: Option<SplitDropZone>,
    accent: Color,
    fg: Color,
    panel_bg: Color,
    on_zone: Box<dyn Fn(Option<SplitDropZone>) -> Message + 'a>,
    on_drop: Message,
}

impl<'a, Message> SplitDropTarget<'a, Message> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        content: impl Into<Element<'a, Message>>,
        any_tab_drag: bool,
        drag_is_active: bool,
        can_split: bool,
        current_zone: Option<SplitDropZone>,
        accent: Color,
        fg: Color,
        panel_bg: Color,
        on_zone: impl Fn(Option<SplitDropZone>) -> Message + 'a,
        on_drop: Message,
    ) -> Self {
        Self {
            content: content.into(),
            any_tab_drag,
            drag_is_active,
            can_split,
            current_zone,
            accent,
            fg,
            panel_bg,
            on_zone: Box::new(on_zone),
            on_drop,
        }
    }
}

impl<'a, Message: Clone + 'a> Widget<Message, Theme, Renderer> for SplitDropTarget<'a, Message> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let child = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        let size = limits.resolve(Length::Fill, Length::Fill, child.size());
        layout::Node::with_children(size, vec![child])
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        if self.any_tab_drag
            && let Event::Mouse(mouse_event) = event
        {
            match mouse_event {
                mouse::Event::CursorMoved { .. } => {
                    let over = cursor.position_in(bounds);
                    let next_zone = if self.can_split {
                        over.and_then(|local| {
                            let rx = local.x / bounds.width.max(1.0);
                            let ry = local.y / bounds.height.max(1.0);
                            if rx <= SPLIT_EDGE_RATIO {
                                Some(SplitDropZone::Left)
                            } else if rx >= 1.0 - SPLIT_EDGE_RATIO {
                                Some(SplitDropZone::Right)
                            } else if ry >= 1.0 - SPLIT_EDGE_RATIO {
                                Some(SplitDropZone::Bottom)
                            } else {
                                None
                            }
                        })
                    } else {
                        None
                    };
                    if next_zone != self.current_zone || (over.is_some() && !self.drag_is_active) {
                        shell.publish((self.on_zone)(next_zone));
                    }
                    if over.is_some() {
                        shell.capture_event();
                        return;
                    }
                }
                mouse::Event::ButtonReleased(mouse::Button::Left) => {
                    shell.publish(self.on_drop.clone());
                    shell.capture_event();
                    return;
                }
                _ => {}
            }
        }

        if let Some(child_layout) = layout.children().next() {
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                event,
                child_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if self.any_tab_drag && cursor.is_over(layout.bounds()) {
            return mouse::Interaction::Grabbing;
        }
        if let Some(child_layout) = layout.children().next() {
            return self.content.as_widget().mouse_interaction(
                &tree.children[0],
                child_layout,
                cursor,
                viewport,
                renderer,
            );
        }
        mouse::Interaction::default()
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if let Some(child_layout) = layout.children().next() {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                child_layout,
                cursor,
                viewport,
            );
        }
        if let Some(zone) = self.current_zone
            && self.can_split
        {
            let bounds = layout.bounds();
            let preview = match zone {
                SplitDropZone::Left => Rectangle {
                    x: bounds.x + 4.0,
                    y: bounds.y + 4.0,
                    width: (bounds.width * 0.35).clamp(96.0, (bounds.width * 0.5).max(96.0)) - 8.0,
                    height: (bounds.height - 8.0).max(24.0),
                },
                SplitDropZone::Right => {
                    let w = (bounds.width * 0.35).clamp(96.0, (bounds.width * 0.5).max(96.0)) - 8.0;
                    Rectangle {
                        x: bounds.x + bounds.width - w - 4.0,
                        y: bounds.y + 4.0,
                        width: w,
                        height: (bounds.height - 8.0).max(24.0),
                    }
                }
                SplitDropZone::Bottom => {
                    let h =
                        (bounds.height * 0.35).clamp(72.0, (bounds.height * 0.5).max(72.0)) - 8.0;
                    Rectangle {
                        x: bounds.x + 4.0,
                        y: bounds.y + bounds.height - h - 4.0,
                        width: (bounds.width - 8.0).max(48.0),
                        height: h,
                    }
                }
            };
            let accent = self.accent;
            let fg = self.fg;
            let panel_bg = self.panel_bg;
            renderer.with_layer(bounds, |renderer| {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: preview,
                        border: Border {
                            color: accent,
                            width: 2.0,
                            radius: 6.0.into(),
                        },
                        ..Default::default()
                    },
                    Color { a: 0.18, ..accent },
                );
                let pill_w = 104.0_f32.min((preview.width - 8.0).max(40.0));
                let pill_h = 28.0_f32.min((preview.height - 8.0).max(20.0));
                let pill = Rectangle {
                    x: preview.x + (preview.width - pill_w) * 0.5,
                    y: preview.y + (preview.height - pill_h) * 0.5,
                    width: pill_w,
                    height: pill_h,
                };
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: pill,
                        border: Border {
                            color: accent,
                            width: 1.0,
                            radius: 6.0.into(),
                        },
                        ..Default::default()
                    },
                    Color {
                        a: 0.92,
                        ..panel_bg
                    },
                );
                renderer.fill_text(
                    text::Text {
                        content: zone.label().to_owned(),
                        bounds: Size::new(pill.width, pill.height),
                        size: 13.0.into(),
                        line_height: text::LineHeight::Relative(1.2),
                        font: Font::DEFAULT,
                        align_x: text::Alignment::Center,
                        align_y: alignment::Vertical::Center,
                        shaping: text::Shaping::Basic,
                        wrapping: text::Wrapping::None,
                    },
                    Point::new(pill.x + pill.width * 0.5, pill.y + pill.height * 0.5),
                    fg,
                    pill,
                );
            });
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: iced::Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let child_layout = layout.children().next()?;
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            child_layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: Clone + 'a> From<SplitDropTarget<'a, Message>> for Element<'a, Message> {
    fn from(target: SplitDropTarget<'a, Message>) -> Self {
        Element::new(target)
    }
}
