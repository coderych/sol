use super::{Desktop, Rect, io, unavailable};
use crate::error::{HostError, HostResult};
use std::collections::{HashMap, HashSet};
use x11rb::{
    connection::Connection,
    protocol::{
        composite::{ConnectionExt as _, Redirect},
        render::{self, ConnectionExt as _, CreatePictureAux, PictOp, Repeat},
        res::{ClientIdMask, ClientIdSpec, ConnectionExt as _},
        shape::{ConnectionExt as _, SK},
        xproto::*,
    },
};

fn unsupported() -> HostError {
    HostError::new(
        "UNSUPPORTED_FEATURE",
        "此 X11 桌面未提供可独立合成的背景或窗口，无法排除 Sol；请选择独立窗口",
    )
}
fn family(mut process: u32) -> bool {
    for _ in 0..64 {
        if process == std::process::id() {
            return true;
        }
        if process <= 1 {
            break;
        }
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{process}/stat")) else {
            break;
        };
        let Some((_, tail)) = stat.rsplit_once(')') else {
            break;
        };
        let Some(parent) = tail
            .split_whitespace()
            .nth(1)
            .and_then(|value| value.parse().ok())
        else {
            break;
        };
        if parent == process {
            break;
        }
        process = parent;
    }
    false
}
fn intersection(a: Rect, b: Rect) -> Option<Rect> {
    let x = i64::from(a.x).max(i64::from(b.x));
    let y = i64::from(a.y).max(i64::from(b.y));
    let right = (i64::from(a.x) + i64::from(a.width)).min(i64::from(b.x) + i64::from(b.width));
    let bottom = (i64::from(a.y) + i64::from(a.height)).min(i64::from(b.y) + i64::from(b.height));
    (right > x && bottom > y).then(|| Rect {
        x: x as i32,
        y: y as i32,
        width: (right - x) as u32,
        height: (bottom - y) as u32,
    })
}
struct Resources<'a> {
    desktop: &'a Desktop,
    pictures: Vec<render::Picture>,
    pixmaps: Vec<Pixmap>,
    redirected: Vec<Window>,
}
impl Resources<'_> {
    fn picture(
        &mut self,
        drawable: Drawable,
        format: render::Pictformat,
        repeat: bool,
    ) -> HostResult<render::Picture> {
        let connection = &self.desktop.connection;
        let picture = connection.generate_id().map_err(io)?;
        let mut attributes = CreatePictureAux::new();
        if repeat {
            attributes = attributes.repeat(Repeat::NORMAL);
        }
        connection
            .render_create_picture(picture, drawable, format, &attributes)
            .map_err(io)?
            .check()
            .map_err(io)?;
        self.pictures.push(picture);
        Ok(picture)
    }
    fn window(&mut self, window: Window) -> HostResult<Pixmap> {
        let connection = &self.desktop.connection;
        let pixmap = connection.generate_id().map_err(io)?;
        if connection
            .composite_name_window_pixmap(window, pixmap)
            .map_err(io)?
            .check()
            .is_err()
        {
            connection
                .composite_redirect_window(window, Redirect::AUTOMATIC)
                .map_err(io)?
                .check()
                .map_err(|_| unsupported())?;
            self.redirected.push(window);
            connection
                .composite_name_window_pixmap(window, pixmap)
                .map_err(io)?
                .check()
                .map_err(|_| unsupported())?;
        }
        self.pixmaps.push(pixmap);
        Ok(pixmap)
    }
}
impl Drop for Resources<'_> {
    fn drop(&mut self) {
        let connection = &self.desktop.connection;
        for picture in &self.pictures {
            let _ = connection.render_free_picture(*picture);
        }
        for pixmap in &self.pixmaps {
            let _ = connection.free_pixmap(*pixmap);
        }
        for window in &self.redirected {
            let _ = connection.composite_unredirect_window(*window, Redirect::AUTOMATIC);
        }
        let _ = connection.flush();
    }
}

// Compose real redirected window pixels on the server, omitting Sol and its child processes.
// Never sample the compositor's final root image: that already contains the controls.
pub(super) fn capture(desktop: &Desktop, rect: Rect) -> HostResult<GetImageReply> {
    let connection = &desktop.connection;
    let setup = connection.setup();
    let root = setup
        .roots
        .iter()
        .find(|screen| screen.root == desktop.root)
        .ok_or_else(unavailable)?;
    let formats = connection
        .render_query_pict_formats()
        .map_err(io)?
        .reply()
        .map_err(|_| unsupported())?;
    let visuals: HashMap<_, _> = formats
        .screens
        .iter()
        .flat_map(|screen| &screen.depths)
        .flat_map(|depth| &depth.visuals)
        .map(|visual| (visual.visual, visual.format))
        .collect();
    let root_format = *visuals.get(&root.root_visual).ok_or_else(unsupported)?;
    let wallpaper = ["_XROOTPMAP_ID", "_XSETROOT_ID"]
        .into_iter()
        .find_map(|name| {
            desktop
                .property(root.root, name, AtomEnum::PIXMAP, 1)
                .ok()
                .and_then(|reply| reply.value32().and_then(|mut values| values.next()))
        })
        .ok_or_else(unsupported)?;
    let geometry = connection
        .get_geometry(wallpaper)
        .map_err(io)?
        .reply()
        .map_err(|_| unsupported())?;
    if geometry.root != root.root
        || geometry.depth != root.root_depth
        || geometry.width == 0
        || geometry.height == 0
    {
        return Err(unsupported());
    }
    let tree = connection
        .query_tree(root.root)
        .map_err(io)?
        .reply()
        .map_err(io)?;
    if tree.children.len() > 4096 {
        return Err(HostError::new("QUOTA_EXCEEDED", "桌面窗口超过 4096 项"));
    }
    let clients = desktop.clients()?;
    let mut requests = Vec::new();
    for window in tree
        .children
        .iter()
        .chain(&clients)
        .copied()
        .collect::<HashSet<_>>()
    {
        requests.push((
            window,
            connection
                .res_query_client_ids(&[ClientIdSpec {
                    client: window,
                    mask: ClientIdMask::LOCAL_CLIENT_PID,
                }])
                .map_err(io)?,
        ));
    }
    let mut owners = HashMap::new();
    for (window, request) in requests {
        let reply = request.reply().map_err(|_| unsupported())?;
        if let Some(pid) = reply
            .ids
            .into_iter()
            .find_map(|id| (id.value.len() == 1).then(|| id.value[0]))
        {
            owners.insert(window, pid);
        }
    }
    let mut excluded = HashSet::new();
    let mut frames = HashSet::new();
    let mut opacity = HashMap::new();
    for client in clients {
        let mut window = client;
        let mut reached_root = false;
        for _ in 0..64 {
            let tree = connection
                .query_tree(window)
                .map_err(io)?
                .reply()
                .map_err(io)?;
            if tree.parent == root.root {
                reached_root = true;
                break;
            }
            if tree.parent == 0 || tree.parent == window {
                return Err(unavailable());
            }
            window = tree.parent;
        }
        if !reached_root {
            return Err(unsupported());
        }
        frames.insert(window);
        if family(*owners.get(&client).ok_or_else(unsupported)?) {
            excluded.insert(window);
        }
        if let Ok(value) = desktop.cardinal(client, "_NET_WM_WINDOW_OPACITY") {
            opacity.insert(window, value);
        }
    }
    let mut resources = Resources {
        desktop,
        pictures: Vec::new(),
        pixmaps: Vec::new(),
        redirected: Vec::new(),
    };
    let output = connection.generate_id().map_err(io)?;
    connection
        .create_pixmap(
            root.root_depth,
            output,
            root.root,
            u16::try_from(rect.width).map_err(io)?,
            u16::try_from(rect.height).map_err(io)?,
        )
        .map_err(io)?
        .check()
        .map_err(io)?;
    resources.pixmaps.push(output);
    let destination = resources.picture(output, root_format, false)?;
    let background = resources.picture(wallpaper, root_format, true)?;
    connection
        .render_composite(
            PictOp::SRC,
            background,
            0u32,
            destination,
            i16::try_from(rect.x).map_err(io)?,
            i16::try_from(rect.y).map_err(io)?,
            0,
            0,
            0,
            0,
            rect.width as u16,
            rect.height as u16,
        )
        .map_err(io)?
        .check()
        .map_err(io)?;
    // QueryTree returns bottom-to-top root children; Composite's overlay is excluded by X11.
    for window in tree.children {
        let attributes = match connection
            .get_window_attributes(window)
            .map_err(io)?
            .reply()
        {
            Ok(attributes) => attributes,
            Err(_) => continue,
        };
        if attributes.map_state != MapState::VIEWABLE
            || attributes.class != WindowClass::INPUT_OUTPUT
        {
            continue;
        }
        if excluded.contains(&window) {
            continue;
        }
        let owner = owners.get(&window).ok_or_else(unsupported)?;
        if family(*owner) {
            continue;
        }
        // An unregistered WM frame may already contain a newly mapped Sol client.
        // Refuse it until its client ownership can be established.
        if !frames.contains(&window)
            && !connection
                .query_tree(window)
                .map_err(io)?
                .reply()
                .map_err(io)?
                .children
                .is_empty()
        {
            return Err(unsupported());
        }
        let geometry = connection
            .get_geometry(window)
            .map_err(io)?
            .reply()
            .map_err(io)?;
        let position = connection
            .translate_coordinates(window, root.root, 0, 0)
            .map_err(io)?
            .reply()
            .map_err(io)?;
        if geometry.root != root.root || !position.same_screen {
            return Err(unavailable());
        }
        let border = i32::from(geometry.border_width);
        let bounds = Rect {
            x: i32::from(position.dst_x) - border,
            y: i32::from(position.dst_y) - border,
            width: u32::from(geometry.width) + border as u32 * 2,
            height: u32::from(geometry.height) + border as u32 * 2,
        };
        let Some(area) = intersection(rect, bounds) else {
            continue;
        };
        let pixmap = resources.window(window)?;
        let source = resources.picture(
            pixmap,
            *visuals.get(&attributes.visual).ok_or_else(unsupported)?,
            false,
        )?;
        let shape = connection
            .shape_get_rectangles(window, SK::BOUNDING)
            .map_err(io)?
            .reply()
            .map_err(|_| unsupported())?;
        connection
            .render_set_picture_clip_rectangles(
                source,
                i16::try_from(border).map_err(io)?,
                i16::try_from(border).map_err(io)?,
                &shape.rectangles,
            )
            .map_err(io)?
            .check()
            .map_err(io)?;
        let alpha = opacity
            .get(&window)
            .copied()
            .or_else(|| desktop.cardinal(window, "_NET_WM_WINDOW_OPACITY").ok())
            .unwrap_or(u32::MAX);
        let mask = if alpha == u32::MAX {
            0
        } else {
            let mask = connection.generate_id().map_err(io)?;
            connection
                .render_create_solid_fill(
                    mask,
                    render::Color {
                        red: 0,
                        green: 0,
                        blue: 0,
                        alpha: (u64::from(alpha) * 65535 / u64::from(u32::MAX)) as u16,
                    },
                )
                .map_err(io)?
                .check()
                .map_err(io)?;
            resources.pictures.push(mask);
            mask
        };
        connection
            .render_composite(
                PictOp::OVER,
                source,
                mask,
                destination,
                i16::try_from(area.x - bounds.x).map_err(io)?,
                i16::try_from(area.y - bounds.y).map_err(io)?,
                0,
                0,
                i16::try_from(area.x - rect.x).map_err(io)?,
                i16::try_from(area.y - rect.y).map_err(io)?,
                area.width as u16,
                area.height as u16,
            )
            .map_err(io)?
            .check()
            .map_err(io)?;
    }
    connection
        .get_image(
            ImageFormat::Z_PIXMAP,
            output,
            0,
            0,
            rect.width as u16,
            rect.height as u16,
            u32::MAX,
        )
        .map_err(io)?
        .reply()
        .map_err(io)
}

#[cfg(test)]
mod tests {
    use super::*;
    use x11rb::wrapper::ConnectionExt as _;
    #[test]
    fn clipping_retains_negative_origins_and_rejects_disjoint_layers() {
        let capture = Rect {
            x: -100,
            y: -50,
            width: 200,
            height: 100,
        };
        let layer = Rect {
            x: -150,
            y: -20,
            width: 80,
            height: 80,
        };
        assert_eq!(
            intersection(capture, layer),
            Some(Rect {
                x: -100,
                y: -20,
                width: 30,
                height: 70
            })
        );
        assert_eq!(intersection(capture, Rect { x: 100, ..layer }), None);
        assert!(family(std::process::id()));
        assert!(!family(0));
    }
    #[test]
    #[ignore = "在隔离 Xvfb/Xephyr 上执行；SOL_M2_X11_TEST_DISPLAY 必须等于 DISPLAY"]
    fn native_composition_keeps_background_pixels_under_a_visible_host_window() {
        let display = std::env::var("DISPLAY").unwrap();
        assert_eq!(std::env::var("SOL_M2_X11_TEST_DISPLAY").unwrap(), display);
        let desktop = Desktop::new().unwrap();
        let connection = &desktop.connection;
        let root = connection
            .setup()
            .roots
            .iter()
            .find(|screen| screen.root == desktop.root)
            .unwrap();
        assert_eq!(
            root.root_depth, 24,
            "fixture requires a 24-bit TrueColor X server"
        );
        let rect = Rect {
            x: 0,
            y: 0,
            width: 32,
            height: 32,
        };
        let atom = desktop.atom("_XROOTPMAP_ID").unwrap();
        let previous = desktop
            .property(root.root, "_XROOTPMAP_ID", AtomEnum::ANY, 1)
            .unwrap();
        let background = connection.generate_id().unwrap();
        let gc = connection.generate_id().unwrap();
        let window = connection.generate_id().unwrap();
        struct Fixture<'a> {
            desktop: &'a Desktop,
            atom: Atom,
            previous: GetPropertyReply,
            background: Pixmap,
            gc: Gcontext,
            window: Window,
        }
        impl Drop for Fixture<'_> {
            fn drop(&mut self) {
                let connection = &self.desktop.connection;
                if let Some(values) = self.previous.value32() {
                    let _ = connection.change_property32(
                        PropMode::REPLACE,
                        self.desktop.root,
                        self.atom,
                        self.previous.type_,
                        &values.collect::<Vec<_>>(),
                    );
                } else {
                    let _ = connection.delete_property(self.desktop.root, self.atom);
                }
                let _ = connection.destroy_window(self.window);
                let _ = connection.free_gc(self.gc);
                let _ = connection.free_pixmap(self.background);
                let _ = connection.flush();
            }
        }
        let _fixture = Fixture {
            desktop: &desktop,
            atom,
            previous,
            background,
            gc,
            window,
        };
        connection
            .create_pixmap(24, background, root.root, 32, 32)
            .unwrap()
            .check()
            .unwrap();
        connection
            .create_gc(gc, background, &CreateGCAux::new().foreground(0x112233))
            .unwrap()
            .check()
            .unwrap();
        connection
            .poly_fill_rectangle(
                background,
                gc,
                &[Rectangle {
                    x: 0,
                    y: 0,
                    width: 32,
                    height: 32,
                }],
            )
            .unwrap()
            .check()
            .unwrap();
        connection
            .change_property32(
                PropMode::REPLACE,
                root.root,
                atom,
                AtomEnum::PIXMAP,
                &[background],
            )
            .unwrap()
            .check()
            .unwrap();
        connection
            .create_window(
                24,
                window,
                root.root,
                0,
                0,
                32,
                32,
                0,
                WindowClass::INPUT_OUTPUT,
                root.root_visual,
                &CreateWindowAux::new()
                    .background_pixel(0xff0000)
                    .override_redirect(1),
            )
            .unwrap()
            .check()
            .unwrap();
        connection.map_window(window).unwrap().check().unwrap();
        let visible = connection
            .get_image(ImageFormat::Z_PIXMAP, root.root, 0, 0, 32, 32, u32::MAX)
            .unwrap()
            .reply()
            .unwrap();
        let excluded = capture(&desktop, rect).unwrap();
        let original = connection
            .get_image(ImageFormat::Z_PIXMAP, background, 0, 0, 32, 32, u32::MAX)
            .unwrap()
            .reply()
            .unwrap();
        let visual = root
            .allowed_depths
            .iter()
            .flat_map(|depth| &depth.visuals)
            .find(|visual| visual.visual_id == root.root_visual)
            .unwrap();
        let format = connection
            .setup()
            .pixmap_formats
            .iter()
            .find(|format| format.depth == 24)
            .unwrap();
        let decode = |reply: GetImageReply| {
            super::super::pixels::decode(
                &reply.data,
                (32, 32),
                super::super::pixels::Format {
                    bytes_per_pixel: usize::from(format.bits_per_pixel) / 8,
                    stride: (32 * usize::from(format.bits_per_pixel))
                        .div_ceil(usize::from(format.scanline_pad))
                        * usize::from(format.scanline_pad)
                        / 8,
                    little_endian: connection.setup().image_byte_order == ImageOrder::LSB_FIRST,
                    masks: [visual.red_mask, visual.green_mask, visual.blue_mask, 0],
                },
            )
            .unwrap()
        };
        let excluded = decode(excluded);
        assert_ne!(
            decode(visible),
            excluded,
            "the fixture must visibly obscure the background"
        );
        assert_eq!(
            excluded,
            decode(original),
            "all original pixels must survive under the omitted window"
        );
    }
}
