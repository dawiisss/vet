use crate::{app::Message, theme_ui::to_iced};
use iced::{
    Element, Event, Length, Rectangle, Renderer, Size, Theme,
    advanced::{
        Clipboard, Layout, Renderer as _, Shell, Widget, layout, overlay, renderer,
        widget::{Tree, tree},
    },
    mouse,
};
use std::time::{Duration, Instant};
use vet_core::{SplitDirection, TabId, ThemePalette, WindowId};
use vet_storage::SidebarPlacement;

const DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(350);
const HIT_THICKNESS: f32 = 5.0;

#[derive(Default)]
struct DividerState {
    dragging: bool,
    last_axis: f32,
    last_click: Option<Instant>,
}

/// Interactive split divider supporting smooth drag-resize and double-click reset.
pub struct SplitDivider {
    pub window: WindowId,
    pub tab: TabId,
    pub direction: SplitDirection,
    pub path: Vec<usize>,
    pub divider_index: usize,
    pub parent_fraction: f32,
    pub palette: ThemePalette,
}

impl Widget<Message, Theme, Renderer> for SplitDivider {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<DividerState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(DividerState::default())
    }

    fn size(&self) -> Size<Length> {
        match self.direction {
            SplitDirection::Horizontal => Size::new(Length::Fixed(HIT_THICKNESS), Length::Fill),
            SplitDirection::Vertical => Size::new(Length::Fill, Length::Fixed(HIT_THICKNESS)),
        }
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        let size = self.size();
        layout::atomic(limits, size.width, size.height)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<DividerState>();
        let Event::Mouse(mouse_event) = event else {
            return;
        };
        let bounds = layout.bounds();
        match mouse_event {
            mouse::Event::ButtonPressed(mouse::Button::Left) => {
                let Some(pos) = cursor.position_over(bounds) else {
                    return;
                };
                let now = Instant::now();
                if state
                    .last_click
                    .is_some_and(|prev| now.duration_since(prev) <= DOUBLE_CLICK_WINDOW)
                {
                    state.last_click = None;
                    state.dragging = false;
                    shell.publish(Message::ResetDivider {
                        window: self.window,
                        tab: self.tab,
                        path: self.path.clone(),
                    });
                } else {
                    state.last_click = Some(now);
                    state.dragging = true;
                    state.last_axis = match self.direction {
                        SplitDirection::Horizontal => pos.x,
                        SplitDirection::Vertical => pos.y,
                    };
                }
                shell.capture_event();
            }
            mouse::Event::CursorMoved { position } if state.dragging => {
                let axis = match self.direction {
                    SplitDirection::Horizontal => position.x,
                    SplitDirection::Vertical => position.y,
                };
                let delta_px = axis - state.last_axis;
                if delta_px.abs() >= 1.0 {
                    state.last_axis = axis;
                    let total_px = match self.direction {
                        SplitDirection::Horizontal => viewport.width * self.parent_fraction,
                        SplitDirection::Vertical => viewport.height * self.parent_fraction,
                    }
                    .max(100.0);
                    shell.publish(Message::ResizeDivider {
                        window: self.window,
                        tab: self.tab,
                        path: self.path.clone(),
                        divider_index: self.divider_index,
                        delta_fraction: delta_px / total_px,
                    });
                }
                shell.capture_event();
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) if state.dragging => {
                state.dragging = false;
                shell.capture_event();
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<DividerState>();
        if state.dragging || cursor.is_over(layout.bounds()) {
            match self.direction {
                SplitDirection::Horizontal => mouse::Interaction::ResizingHorizontally,
                SplitDirection::Vertical => mouse::Interaction::ResizingVertically,
            }
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<DividerState>();
        let bounds = layout.bounds();
        let active = state.dragging || cursor.is_over(bounds);
        let bg = to_iced(self.palette.mantle());
        let line = if active {
            to_iced(self.palette.accent)
        } else {
            to_iced(self.palette.border())
        };
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                ..Default::default()
            },
            bg,
        );
        let line_bounds = match self.direction {
            SplitDirection::Horizontal => Rectangle {
                x: bounds.x + (bounds.width - if active { 3.0 } else { 1.0 }) * 0.5,
                width: if active { 3.0 } else { 1.0 },
                ..bounds
            },
            SplitDirection::Vertical => Rectangle {
                y: bounds.y + (bounds.height - if active { 3.0 } else { 1.0 }) * 0.5,
                height: if active { 3.0 } else { 1.0 },
                ..bounds
            },
        };
        renderer.fill_quad(
            renderer::Quad {
                bounds: line_bounds,
                ..Default::default()
            },
            line,
        );
    }
}

const SIDEBAR_EDGE_HIT: f32 = 6.0;

#[derive(Default)]
struct SidebarResizeState {
    dragging: bool,
    last_x: f32,
    last_click: Option<Instant>,
}

/// Zero-gap wrapper around the sidebar that overlays an invisible resize hit strip
/// on its inner edge, only revealing the accent resize bar on hover or drag.
pub struct ResizableSidebar<'a> {
    content: Element<'a, Message>,
    placement: SidebarPlacement,
    palette: ThemePalette,
}

impl<'a> ResizableSidebar<'a> {
    pub fn new(
        content: impl Into<Element<'a, Message>>,
        placement: SidebarPlacement,
        palette: ThemePalette,
    ) -> Self {
        Self {
            content: content.into(),
            placement,
            palette,
        }
    }

    fn edge_bounds(&self, bounds: Rectangle) -> Rectangle {
        match self.placement {
            SidebarPlacement::Right => Rectangle {
                x: bounds.x,
                y: bounds.y,
                width: SIDEBAR_EDGE_HIT,
                height: bounds.height,
            },
            SidebarPlacement::Left => Rectangle {
                x: bounds.x + bounds.width - SIDEBAR_EDGE_HIT,
                y: bounds.y,
                width: SIDEBAR_EDGE_HIT,
                height: bounds.height,
            },
        }
    }
}

impl<'a> Widget<Message, Theme, Renderer> for ResizableSidebar<'a> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<SidebarResizeState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(SidebarResizeState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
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
        layout::Node::with_children(child.size(), vec![child])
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
        let state = tree.state.downcast_mut::<SidebarResizeState>();
        let edge = self.edge_bounds(layout.bounds());
        if let Event::Mouse(mouse_event) = event {
            match mouse_event {
                mouse::Event::ButtonPressed(mouse::Button::Left) => {
                    if let Some(pos) = cursor.position_over(edge) {
                        let now = Instant::now();
                        if state
                            .last_click
                            .is_some_and(|prev| now.duration_since(prev) <= DOUBLE_CLICK_WINDOW)
                        {
                            state.last_click = None;
                            state.dragging = false;
                            shell.publish(Message::SidebarResizeReset);
                        } else {
                            state.last_click = Some(now);
                            state.dragging = true;
                            state.last_x = pos.x;
                        }
                        shell.capture_event();
                        return;
                    }
                }
                mouse::Event::CursorMoved { position } if state.dragging => {
                    let dx = position.x - state.last_x;
                    if dx.abs() >= 1.0 {
                        state.last_x = position.x;
                        let signed_delta = match self.placement {
                            SidebarPlacement::Left => dx,
                            SidebarPlacement::Right => -dx,
                        };
                        shell.publish(Message::SidebarResizeDelta(signed_delta));
                    }
                    shell.capture_event();
                    return;
                }
                mouse::Event::ButtonReleased(mouse::Button::Left) if state.dragging => {
                    state.dragging = false;
                    shell.publish(Message::SidebarResizeCommit);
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
        let state = tree.state.downcast_ref::<SidebarResizeState>();
        if state.dragging || cursor.is_over(self.edge_bounds(layout.bounds())) {
            return mouse::Interaction::ResizingHorizontally;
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
        let state = tree.state.downcast_ref::<SidebarResizeState>();
        let bounds = layout.bounds();
        let edge = self.edge_bounds(bounds);
        if state.dragging || cursor.is_over(edge) {
            let line_bounds = match self.placement {
                SidebarPlacement::Right => Rectangle {
                    x: bounds.x,
                    y: bounds.y,
                    width: 2.0,
                    height: bounds.height,
                },
                SidebarPlacement::Left => Rectangle {
                    x: bounds.x + bounds.width - 2.0,
                    y: bounds.y,
                    width: 2.0,
                    height: bounds.height,
                },
            };
            renderer.with_layer(bounds, |renderer| {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: line_bounds,
                        ..Default::default()
                    },
                    to_iced(self.palette.accent),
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

impl<'a> From<ResizableSidebar<'a>> for Element<'a, Message> {
    fn from(sidebar: ResizableSidebar<'a>) -> Self {
        Element::new(sidebar)
    }
}
