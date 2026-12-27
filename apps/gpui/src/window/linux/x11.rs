use x11rb::{
    connection::Connection,
    protocol::{
        randr::ConnectionExt as _,
        xproto::{AtomEnum, ConnectionExt as _},
    },
};

pub(super) fn probe(logical_width: f32) -> Option<[f32; 4]> {
    let (conn, screen) = x11rb::connect(None).ok()?;
    let screen = conn.setup().roots.get(screen)?;
    let root = screen.root;
    let scale = f32::from(screen.width_in_pixels) / logical_width;
    let property = |name: &[u8]| -> Option<Vec<u32>> {
        let atom = conn.intern_atom(true, name).ok()?.reply().ok()?.atom;
        if atom == 0 {
            return None;
        }
        let values = conn
            .get_property(false, root, atom, AtomEnum::CARDINAL, 0, 4096)
            .ok()?
            .reply()
            .ok()?;
        values.value32().map(|items| items.collect())
    };
    let desktop = property(b"_NET_CURRENT_DESKTOP")
        .and_then(|v| v.first().copied())
        .unwrap_or(0);
    let areas = property(b"_NET_WORKAREA").unwrap_or_default();
    let monitors = conn
        .randr_get_monitors(root, true)
        .ok()
        .and_then(|r| r.reply().ok());
    let monitor = monitors
        .as_ref()
        .and_then(|reply| {
            reply
                .monitors
                .iter()
                .find(|m| m.primary)
                .or_else(|| reply.monitors.first())
        })
        .map(|m| {
            [
                i32::from(m.x),
                i32::from(m.y),
                i32::from(m.width),
                i32::from(m.height),
            ]
        })
        .unwrap_or([
            0,
            0,
            i32::from(screen.width_in_pixels),
            i32::from(screen.height_in_pixels),
        ]);
    super::monitor_area(monitor, &areas, desktop, scale)
}
