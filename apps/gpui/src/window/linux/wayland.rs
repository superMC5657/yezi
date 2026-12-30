use super::WaylandGeometry as Probe;
use wayland_client::{
    delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_compositor, wl_registry, wl_surface},
    Connection, Dispatch, QueueHandle,
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

/// 用不附加缓冲区的 surface 请求初始布局，合成器不会显示它。
/// configure_bounds 与最大化客户区均已是逻辑像素，不再按输出缩放。
pub(super) fn probe() -> Result<Probe, Box<dyn std::error::Error>> {
    let connection = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Probe>(&connection)?;
    let handle = queue.handle();
    let compositor = globals.bind::<wl_compositor::WlCompositor, _, _>(&handle, 1..=4, ())?;
    let shell = globals.bind::<xdg_wm_base::XdgWmBase, _, _>(&handle, 1..=4, ())?;
    let surface = compositor.create_surface(&handle, ());
    let xdg = shell.get_xdg_surface(&surface, &handle, ());
    let window = xdg.get_toplevel(&handle, ());
    window.set_maximized();
    surface.commit();
    let state = super::initial_geometry(|state| queue.roundtrip(state).map(|_| ()))?;
    window.destroy();
    xdg.destroy();
    surface.destroy();
    shell.destroy();
    connection.flush()?;
    Ok(state)
}

delegate_noop!(Probe: ignore wl_compositor::WlCompositor);
delegate_noop!(Probe: ignore wl_surface::WlSurface);

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Probe {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Probe {
    fn event(
        _: &mut Self,
        shell: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            shell.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for Probe {
    fn event(
        state: &mut Self,
        surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            surface.ack_configure(serial);
            state.configured = true;
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Probe {
    fn event(
        state: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::ConfigureBounds { width, height } => {
                state.bounds = Some((width, height));
            }
            xdg_toplevel::Event::Configure {
                width,
                height,
                states,
            } => {
                let maximized = (xdg_toplevel::State::Maximized as u32).to_ne_bytes();
                state.maximized = states
                    .as_chunks::<4>()
                    .0
                    .contains(&maximized)
                    .then_some((width, height));
            }
            _ => {}
        }
    }
}
