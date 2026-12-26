//! Crisp resolution-independent icons drawn with Iced vector geometry and quads
//! so every titlebar control, app icon, and sidebar panel icon renders
//! identically on `tiny-skia` and `wgpu` without depending on system emoji or
//! icon fonts.

use iced::{
    Border, Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, Vector,
    advanced::{
        Layout, Renderer as _, Widget,
        graphics::geometry::{self, LineCap, LineJoin, Path, Renderer as _, Stroke},
        layout,
        renderer::Quad,
        widget::Tree,
    },
    mouse, window,
};
use std::{io::Cursor, sync::OnceLock};

const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/icon.png");
const WINDOW_ICON_SIZE: u32 = 128;

/// Decodes the bundled Vet app icon PNG into an RGBA window icon suitable for
/// X11 `_NET_WM_ICON`, Wayland, and desktop taskbars.
pub fn app_window_icon() -> Option<window::Icon> {
    static CACHED: OnceLock<Option<window::Icon>> = OnceLock::new();
    CACHED.get_or_init(decode_app_window_icon).clone()
}

fn decode_app_window_icon() -> Option<window::Icon> {
    let mut decoder = png::Decoder::new(Cursor::new(APP_ICON_PNG));
    decoder.set_transformations(png::Transformations::STRIP_16 | png::Transformations::EXPAND);
    let mut reader = decoder.read_info().ok()?;
    let buf_len = reader.output_buffer_size()?;
    let mut raw = vec![0u8; buf_len];
    let info = reader.next_frame(&mut raw).ok()?;
    let bytes = &raw[..info.buffer_size()];

    let src_rgba = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for chunk in bytes.as_chunks::<3>().0 {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        _ => return None,
    };

    let (rgba, width, height) = if info.width > WINDOW_ICON_SIZE && info.height > WINDOW_ICON_SIZE {
        (
            downsample_rgba(
                &src_rgba,
                info.width,
                info.height,
                WINDOW_ICON_SIZE,
                WINDOW_ICON_SIZE,
            ),
            WINDOW_ICON_SIZE,
            WINDOW_ICON_SIZE,
        )
    } else {
        (src_rgba, info.width, info.height)
    };

    window::icon::from_rgba(rgba, width, height).ok()
}

/// Premultiplied-alpha box filter downsampling so transparent rounded corners
/// stay smooth without dark fringes.
fn downsample_rgba(src: &[u8], src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> Vec<u8> {
    let mut dst = vec![0u8; (dst_w * dst_h * 4) as usize];
    for dy in 0..dst_h {
        let y0 = (dy * src_h) / dst_h;
        let y1 = (((dy + 1) * src_h) / dst_h).max(y0 + 1).min(src_h);
        for dx in 0..dst_w {
            let x0 = (dx * src_w) / dst_w;
            let x1 = (((dx + 1) * src_w) / dst_w).max(x0 + 1).min(src_w);
            let mut r_sum: u64 = 0;
            let mut g_sum: u64 = 0;
            let mut b_sum: u64 = 0;
            let mut a_sum: u64 = 0;
            let mut count: u64 = 0;
            for sy in y0..y1 {
                let row_off = (sy * src_w) as usize;
                for sx in x0..x1 {
                    let idx = (row_off + sx as usize) * 4;
                    let a = u64::from(src[idx + 3]);
                    r_sum += u64::from(src[idx]) * a;
                    g_sum += u64::from(src[idx + 1]) * a;
                    b_sum += u64::from(src[idx + 2]) * a;
                    a_sum += a;
                    count += 1;
                }
            }
            let out_idx = ((dy * dst_w + dx) * 4) as usize;
            let avg_a = a_sum.checked_div(count).unwrap_or(0);
            if let (Some(r), Some(g), Some(b)) = (
                r_sum.checked_div(a_sum),
                g_sum.checked_div(a_sum),
                b_sum.checked_div(a_sum),
            ) {
                dst[out_idx] = r.min(255) as u8;
                dst[out_idx + 1] = g.min(255) as u8;
                dst[out_idx + 2] = b.min(255) as u8;
                dst[out_idx + 3] = avg_a.min(255) as u8;
            }
        }
    }
    dst
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconKind {
    // App branding icon
    AppIcon,
    // TitleBar controls
    Info,
    Settings,
    Minimize,
    Maximize,
    Close,
    // 12 Sidebar panels
    Workspace,
    Search,
    Git,
    Profiles,
    Scripts,
    Docker,
    Ports,
    System,
    Snippets,
    Clipboard,
    Connections,
    History,
}

impl IconKind {
    pub fn for_panel(panel_id: &str) -> Self {
        match panel_id {
            "workspace" => Self::Workspace,
            "search" => Self::Search,
            "git" => Self::Git,
            "profiles" => Self::Profiles,
            "scripts" => Self::Scripts,
            "docker" => Self::Docker,
            "ports" => Self::Ports,
            "system" => Self::System,
            "snippets" => Self::Snippets,
            "clipboard" => Self::Clipboard,
            "connections" => Self::Connections,
            "history" => Self::History,
            _ => Self::Workspace,
        }
    }
}

pub fn icon<'a, Message: 'a>(kind: IconKind, size: f32, color: Color) -> Element<'a, Message> {
    Element::new(IconWidget {
        kind,
        size,
        color: Some(color),
    })
}

/// Renders an icon inheriting `style.text_color` from its parent widget (e.g.
/// button hover/pressed color transitions).
pub fn icon_themed<'a, Message: 'a>(kind: IconKind, size: f32) -> Element<'a, Message> {
    Element::new(IconWidget {
        kind,
        size,
        color: None,
    })
}

/// Renders the official Vet `>_` rounded-square app icon.
pub fn app_icon<'a, Message: 'a>(size: f32) -> Element<'a, Message> {
    Element::new(IconWidget {
        kind: IconKind::AppIcon,
        size,
        color: None,
    })
}

struct IconWidget {
    kind: IconKind,
    size: f32,
    color: Option<Color>,
}

fn fill_rect(renderer: &mut Renderer, rect: Rectangle, color: Color, radius: f32) {
    renderer.fill_quad(
        Quad {
            bounds: rect,
            border: Border {
                radius: radius.into(),
                ..Default::default()
            },
            ..Default::default()
        },
        color,
    );
}

fn stroke_rect(renderer: &mut Renderer, rect: Rectangle, color: Color, width: f32, radius: f32) {
    renderer.fill_quad(
        Quad {
            bounds: rect,
            border: Border {
                color,
                width,
                radius: radius.into(),
            },
            ..Default::default()
        },
        Color::TRANSPARENT,
    );
}

fn draw_vector(
    renderer: &mut Renderer,
    bounds: Rectangle,
    draw_fn: impl FnOnce(&mut geometry::Frame<Renderer>, f32),
) {
    let s = bounds.width.min(bounds.height);
    let mut frame = geometry::Frame::new(renderer, bounds.size());
    draw_fn(&mut frame, s);
    let geom = frame.into_geometry();
    renderer.with_translation(Vector::new(bounds.x, bounds.y), |renderer| {
        renderer.draw_geometry(geom);
    });
}

fn round_stroke(color: Color, width: f32) -> Stroke<'static> {
    Stroke {
        style: geometry::Style::Solid(color),
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    }
}

/// Exact Lucide/Feather `Settings` 8-tooth gear outer path matching
/// `src/renderer/src/shared/components/TitleBar.tsx` (`viewBox="0 0 24 24"`).
fn settings_gear_path(scale: f32) -> Path {
    let pt = |x: f32, y: f32| Point::new(x * scale, y * scale);
    Path::new(|b| {
        b.move_to(pt(19.400, 15.000));
        b.bezier_curve_to(pt(19.128, 15.617), pt(19.258, 16.338), pt(19.730, 16.820));
        b.line_to(pt(19.790, 16.880));
        b.bezier_curve_to(pt(20.166, 17.255), pt(20.377, 17.764), pt(20.377, 18.295));
        b.bezier_curve_to(pt(20.377, 18.826), pt(20.166, 19.335), pt(19.790, 19.710));
        b.bezier_curve_to(pt(19.415, 20.086), pt(18.906, 20.297), pt(18.375, 20.297));
        b.bezier_curve_to(pt(17.844, 20.297), pt(17.335, 20.086), pt(16.960, 19.710));
        b.line_to(pt(16.900, 19.650));
        b.bezier_curve_to(pt(16.418, 19.178), pt(15.697, 19.048), pt(15.080, 19.320));
        b.bezier_curve_to(pt(14.476, 19.579), pt(14.083, 20.172), pt(14.080, 20.830));
        b.line_to(pt(14.080, 21.000));
        b.bezier_curve_to(pt(14.080, 22.105), pt(13.185, 23.000), pt(12.080, 23.000));
        b.bezier_curve_to(pt(10.975, 23.000), pt(10.080, 22.105), pt(10.080, 21.000));
        b.line_to(pt(10.080, 20.910));
        b.bezier_curve_to(pt(10.064, 20.233), pt(9.636, 19.634), pt(9.000, 19.400));
        b.bezier_curve_to(pt(8.383, 19.128), pt(7.662, 19.258), pt(7.180, 19.730));
        b.line_to(pt(7.120, 19.790));
        b.bezier_curve_to(pt(6.745, 20.166), pt(6.236, 20.377), pt(5.705, 20.377));
        b.bezier_curve_to(pt(5.174, 20.377), pt(4.665, 20.166), pt(4.290, 19.790));
        b.bezier_curve_to(pt(3.914, 19.415), pt(3.703, 18.906), pt(3.703, 18.375));
        b.bezier_curve_to(pt(3.703, 17.844), pt(3.914, 17.335), pt(4.290, 16.960));
        b.line_to(pt(4.350, 16.900));
        b.bezier_curve_to(pt(4.822, 16.418), pt(4.952, 15.697), pt(4.680, 15.080));
        b.bezier_curve_to(pt(4.421, 14.476), pt(3.828, 14.083), pt(3.170, 14.080));
        b.line_to(pt(3.000, 14.080));
        b.bezier_curve_to(pt(1.895, 14.080), pt(1.000, 13.185), pt(1.000, 12.080));
        b.bezier_curve_to(pt(1.000, 10.975), pt(1.895, 10.080), pt(3.000, 10.080));
        b.line_to(pt(3.090, 10.080));
        b.bezier_curve_to(pt(3.767, 10.064), pt(4.366, 9.636), pt(4.600, 9.000));
        b.bezier_curve_to(pt(4.872, 8.383), pt(4.742, 7.662), pt(4.270, 7.180));
        b.line_to(pt(4.210, 7.120));
        b.bezier_curve_to(pt(3.834, 6.745), pt(3.623, 6.236), pt(3.623, 5.705));
        b.bezier_curve_to(pt(3.623, 5.174), pt(3.834, 4.665), pt(4.210, 4.290));
        b.bezier_curve_to(pt(4.585, 3.914), pt(5.094, 3.703), pt(5.625, 3.703));
        b.bezier_curve_to(pt(6.156, 3.703), pt(6.665, 3.914), pt(7.040, 4.290));
        b.line_to(pt(7.100, 4.350));
        b.bezier_curve_to(pt(7.582, 4.822), pt(8.303, 4.952), pt(8.920, 4.680));
        b.line_to(pt(9.000, 4.680));
        b.bezier_curve_to(pt(9.604, 4.421), pt(9.997, 3.828), pt(10.000, 3.170));
        b.line_to(pt(10.000, 3.000));
        b.bezier_curve_to(pt(10.000, 1.895), pt(10.895, 1.000), pt(12.000, 1.000));
        b.bezier_curve_to(pt(13.105, 1.000), pt(14.000, 1.895), pt(14.000, 3.000));
        b.line_to(pt(14.000, 3.090));
        b.bezier_curve_to(pt(14.003, 3.748), pt(14.396, 4.341), pt(15.000, 4.600));
        b.bezier_curve_to(pt(15.617, 4.872), pt(16.338, 4.742), pt(16.820, 4.270));
        b.line_to(pt(16.880, 4.210));
        b.bezier_curve_to(pt(17.255, 3.834), pt(17.764, 3.623), pt(18.295, 3.623));
        b.bezier_curve_to(pt(18.826, 3.623), pt(19.335, 3.834), pt(19.710, 4.210));
        b.bezier_curve_to(pt(20.086, 4.585), pt(20.297, 5.094), pt(20.297, 5.625));
        b.bezier_curve_to(pt(20.297, 6.156), pt(20.086, 6.665), pt(19.710, 7.040));
        b.line_to(pt(19.650, 7.100));
        b.bezier_curve_to(pt(19.178, 7.582), pt(19.048, 8.303), pt(19.320, 8.920));
        b.line_to(pt(19.320, 9.000));
        b.bezier_curve_to(pt(19.579, 9.604), pt(20.172, 9.997), pt(20.830, 10.000));
        b.line_to(pt(21.000, 10.000));
        b.bezier_curve_to(pt(22.105, 10.000), pt(23.000, 10.895), pt(23.000, 12.000));
        b.bezier_curve_to(pt(23.000, 13.105), pt(22.105, 14.000), pt(21.000, 14.000));
        b.line_to(pt(20.910, 14.000));
        b.bezier_curve_to(pt(20.252, 14.003), pt(19.659, 14.396), pt(19.400, 15.000));
        b.close();
    })
}

impl<Message> Widget<Message, Theme, Renderer> for IconWidget {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.size), Length::Fixed(self.size))
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        _limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(Size::new(self.size, self.size))
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        style: &iced::advanced::renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let b = layout.bounds();
        let s = b.width.min(b.height);
        let x = b.x;
        let y = b.y;
        let c = self.color.unwrap_or(style.text_color);
        let sw = (s * 0.11).clamp(1.2, 2.0);
        let r_rect = |rx: f32, ry: f32, rw: f32, rh: f32| {
            Rectangle::new(
                Point::new(x + rx * s, y + ry * s),
                Size::new(rw * s, rh * s),
            )
        };

        match self.kind {
            IconKind::AppIcon => {
                // Rounded dark square matching `resources/icon.png` (#1e1e2e fill,
                // #313244 border) with crisp geometric `>_` prompt (#cdd6f4).
                let bg = Color::from_rgb8(0x1e, 0x1e, 0x2e);
                let border_color = Color::from_rgb8(0x31, 0x32, 0x44);
                let prompt = Color::from_rgb8(0xcd, 0xd6, 0xf4);
                let pad = s * (64.0 / 1024.0);
                let inner = s - pad * 2.0;
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(
                            Point::new(x + pad, y + pad),
                            Size::new(inner, inner),
                        ),
                        border: Border {
                            color: border_color,
                            width: (s * (10.0 / 1024.0)).max(1.0),
                            radius: (s * (220.0 / 1024.0)).into(),
                        },
                        ..Default::default()
                    },
                    bg,
                );
                draw_vector(renderer, b, |frame, sz| {
                    let scale = sz / 1024.0;
                    let stroke_w = (46.0 * scale).max(1.4);
                    let chevron = Path::new(|p| {
                        p.move_to(Point::new(280.0 * scale, 392.0 * scale));
                        p.line_to(Point::new(464.0 * scale, 494.0 * scale));
                        p.line_to(Point::new(280.0 * scale, 596.0 * scale));
                    });
                    frame.stroke(
                        &chevron,
                        Stroke {
                            style: geometry::Style::Solid(prompt),
                            width: stroke_w,
                            line_cap: LineCap::Round,
                            line_join: LineJoin::Miter,
                            ..Stroke::default()
                        },
                    );
                    let underscore = Path::line(
                        Point::new(489.0 * scale, 730.0 * scale),
                        Point::new(744.0 * scale, 730.0 * scale),
                    );
                    frame.stroke(&underscore, round_stroke(prompt, stroke_w));
                });
            }
            IconKind::Info => {
                // Exact Lucide/Feather Info icon from TitleBar.tsx (24x24, strokeWidth 2)
                draw_vector(renderer, b, |frame, sz| {
                    let scale = sz / 24.0;
                    let stroke = round_stroke(c, (2.0 * scale).max(1.15));
                    frame.stroke(
                        &Path::circle(Point::new(12.0 * scale, 12.0 * scale), 10.0 * scale),
                        stroke,
                    );
                    frame.stroke(
                        &Path::line(
                            Point::new(12.0 * scale, 16.0 * scale),
                            Point::new(12.0 * scale, 12.0 * scale),
                        ),
                        stroke,
                    );
                    frame.fill(
                        &Path::circle(
                            Point::new(12.0 * scale, 8.0 * scale),
                            (1.1 * scale).max(0.8),
                        ),
                        c,
                    );
                });
            }
            IconKind::Settings => {
                // Exact 8-tooth Lucide/Feather Settings gear from TitleBar.tsx (24x24, strokeWidth 2)
                draw_vector(renderer, b, |frame, sz| {
                    let scale = sz / 24.0;
                    let stroke = round_stroke(c, (2.0 * scale).max(1.15));
                    frame.stroke(&settings_gear_path(scale), stroke);
                    frame.stroke(
                        &Path::circle(Point::new(12.0 * scale, 12.0 * scale), 3.0 * scale),
                        stroke,
                    );
                });
            }
            IconKind::Minimize => {
                // Exact TitleBar.tsx Minimize line (14x14, x=2..12, y=7, strokeWidth 1.5)
                draw_vector(renderer, b, |frame, sz| {
                    let scale = sz / 14.0;
                    let line = Path::line(
                        Point::new(2.0 * scale, 7.0 * scale),
                        Point::new(12.0 * scale, 7.0 * scale),
                    );
                    frame.stroke(
                        &line,
                        Stroke {
                            style: geometry::Style::Solid(c),
                            width: (1.5 * scale).max(1.2),
                            line_cap: LineCap::Butt,
                            ..Stroke::default()
                        },
                    );
                });
            }
            IconKind::Maximize => {
                // Exact TitleBar.tsx Maximize square (14x14, rect 2,2 10x10, strokeWidth 1.5)
                draw_vector(renderer, b, |frame, sz| {
                    let scale = sz / 14.0;
                    let rect = Path::rectangle(
                        Point::new(2.0 * scale, 2.0 * scale),
                        Size::new(10.0 * scale, 10.0 * scale),
                    );
                    frame.stroke(
                        &rect,
                        Stroke {
                            style: geometry::Style::Solid(c),
                            width: (1.5 * scale).max(1.2),
                            line_join: LineJoin::Miter,
                            ..Stroke::default()
                        },
                    );
                });
            }
            IconKind::Close => {
                // Exact TitleBar.tsx Close X (14x14, (3,3)-(11,11) & (11,3)-(3,11), strokeWidth 1.5)
                draw_vector(renderer, b, |frame, sz| {
                    let scale = sz / 14.0;
                    let stroke = Stroke {
                        style: geometry::Style::Solid(c),
                        width: (1.5 * scale).max(1.25),
                        line_cap: LineCap::Butt,
                        ..Stroke::default()
                    };
                    frame.stroke(
                        &Path::line(
                            Point::new(3.0 * scale, 3.0 * scale),
                            Point::new(11.0 * scale, 11.0 * scale),
                        ),
                        stroke,
                    );
                    frame.stroke(
                        &Path::line(
                            Point::new(11.0 * scale, 3.0 * scale),
                            Point::new(3.0 * scale, 11.0 * scale),
                        ),
                        stroke,
                    );
                });
            }
            IconKind::Workspace => {
                // Folder tab + folder body
                fill_rect(renderer, r_rect(0.10, 0.18, 0.36, 0.14), c, 1.5);
                stroke_rect(renderer, r_rect(0.10, 0.28, 0.80, 0.56), c, sw, 2.0);
            }
            IconKind::Search => {
                // Crisp vector magnifying lens + diagonal handle
                draw_vector(renderer, b, |frame, sz| {
                    let stroke = round_stroke(c, sw);
                    frame.stroke(
                        &Path::circle(Point::new(0.42 * sz, 0.42 * sz), 0.28 * sz),
                        stroke,
                    );
                    frame.stroke(
                        &Path::line(
                            Point::new(0.62 * sz, 0.62 * sz),
                            Point::new(0.86 * sz, 0.86 * sz),
                        ),
                        stroke,
                    );
                });
            }
            IconKind::Git => {
                // Main stem + branch node + branch arm
                fill_rect(renderer, r_rect(0.24, 0.22, 0.10, 0.56), c, 0.5);
                stroke_rect(renderer, r_rect(0.16, 0.10, 0.26, 0.26), c, sw, s * 0.13);
                stroke_rect(renderer, r_rect(0.16, 0.64, 0.26, 0.26), c, sw, s * 0.13);
                stroke_rect(renderer, r_rect(0.58, 0.24, 0.26, 0.26), c, sw, s * 0.13);
                fill_rect(renderer, r_rect(0.32, 0.46, 0.42, 0.10), c, 1.0);
                fill_rect(renderer, r_rect(0.66, 0.46, 0.10, 0.08), c, 0.5);
            }
            IconKind::Profiles => {
                // Bookmark / user badge
                stroke_rect(renderer, r_rect(0.22, 0.10, 0.56, 0.78), c, sw, 2.0);
                fill_rect(renderer, r_rect(0.34, 0.28, 0.32, 0.10), c, 1.0);
                fill_rect(renderer, r_rect(0.34, 0.48, 0.22, 0.10), c, 1.0);
            }
            IconKind::Scripts => {
                // Play / task runner box with play bar
                stroke_rect(renderer, r_rect(0.10, 0.14, 0.80, 0.72), c, sw, 2.0);
                fill_rect(renderer, r_rect(0.34, 0.30, 0.12, 0.40), c, 1.0);
                fill_rect(renderer, r_rect(0.46, 0.36, 0.12, 0.28), c, 1.0);
                fill_rect(renderer, r_rect(0.58, 0.43, 0.12, 0.14), c, 1.0);
            }
            IconKind::Docker => {
                // Container stack (whale / boxes)
                fill_rect(renderer, r_rect(0.14, 0.54, 0.72, 0.24), c, 2.5);
                fill_rect(renderer, r_rect(0.20, 0.32, 0.16, 0.16), c, 1.0);
                fill_rect(renderer, r_rect(0.41, 0.32, 0.16, 0.16), c, 1.0);
                fill_rect(renderer, r_rect(0.62, 0.32, 0.16, 0.16), c, 1.0);
                fill_rect(renderer, r_rect(0.41, 0.12, 0.16, 0.16), c, 1.0);
            }
            IconKind::Ports => {
                // Plug / network socket
                fill_rect(renderer, r_rect(0.28, 0.10, 0.12, 0.24), c, 1.0);
                fill_rect(renderer, r_rect(0.60, 0.10, 0.12, 0.24), c, 1.0);
                stroke_rect(renderer, r_rect(0.20, 0.32, 0.60, 0.34), c, sw, 3.0);
                fill_rect(renderer, r_rect(0.44, 0.64, 0.12, 0.26), c, 1.0);
            }
            IconKind::System => {
                // Bar-chart / monitor metrics
                fill_rect(renderer, r_rect(0.14, 0.52, 0.16, 0.34), c, 1.5);
                fill_rect(renderer, r_rect(0.42, 0.22, 0.16, 0.64), c, 1.5);
                fill_rect(renderer, r_rect(0.70, 0.36, 0.16, 0.50), c, 1.5);
            }
            IconKind::Snippets => {
                // Code block lines inside frame
                stroke_rect(renderer, r_rect(0.12, 0.14, 0.76, 0.72), c, sw, 2.0);
                fill_rect(renderer, r_rect(0.24, 0.30, 0.32, 0.10), c, 1.0);
                fill_rect(renderer, r_rect(0.24, 0.46, 0.50, 0.10), c, 1.0);
                fill_rect(renderer, r_rect(0.24, 0.62, 0.26, 0.10), c, 1.0);
            }
            IconKind::Clipboard => {
                // Clipboard top clip + board
                fill_rect(renderer, r_rect(0.32, 0.08, 0.36, 0.16), c, 1.5);
                stroke_rect(renderer, r_rect(0.18, 0.18, 0.64, 0.72), c, sw, 2.0);
                fill_rect(renderer, r_rect(0.30, 0.42, 0.40, 0.10), c, 1.0);
                fill_rect(renderer, r_rect(0.30, 0.60, 0.30, 0.10), c, 1.0);
            }
            IconKind::Connections => {
                // Globe / remote network circle + meridian + equator
                stroke_rect(renderer, r_rect(0.10, 0.10, 0.80, 0.80), c, sw, s * 0.40);
                stroke_rect(
                    renderer,
                    r_rect(0.30, 0.10, 0.40, 0.80),
                    c,
                    sw * 0.85,
                    s * 0.20,
                );
                fill_rect(renderer, r_rect(0.12, 0.46, 0.76, 0.09), c, 0.5);
            }
            IconKind::History => {
                // Clock face + hands
                stroke_rect(renderer, r_rect(0.10, 0.10, 0.80, 0.80), c, sw, s * 0.40);
                fill_rect(renderer, r_rect(0.45, 0.24, 0.10, 0.30), c, 1.0);
                fill_rect(renderer, r_rect(0.45, 0.46, 0.26, 0.10), c, 1.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_app_icon_decodes_to_128x128_vet_icon() {
        let icon = app_window_icon().expect("bundled app icon must decode");
        let (rgba, size) = icon.into_raw();
        assert_eq!(size.width, WINDOW_ICON_SIZE);
        assert_eq!(size.height, WINDOW_ICON_SIZE);
        assert_eq!(
            rgba.len(),
            (WINDOW_ICON_SIZE * WINDOW_ICON_SIZE * 4) as usize
        );

        // Transparent outer corner outside rounded square.
        assert_eq!(rgba[3], 0, "top-left corner should be transparent");

        // Top-center inside rounded square should be Catppuccin Mocha base #1e1e2e.
        let bg_idx = ((24 * WINDOW_ICON_SIZE + 64) * 4) as usize;
        assert_eq!(
            &rgba[bg_idx..bg_idx + 4],
            &[0x1e, 0x1e, 0x2e, 0xff],
            "app icon background should match #1e1e2e"
        );

        // Prompt glyph pixels (`>_`) should include bright #cdd6f4 pixels.
        let has_prompt = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] >= 195 && p[1] >= 205 && p[2] >= 235 && p[3] == 255);
        assert!(has_prompt, "app icon should contain #cdd6f4 prompt pixels");
    }
}
