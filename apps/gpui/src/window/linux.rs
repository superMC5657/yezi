//! Linux 的 GPUI 显示器边界包含面板。系统提供的工作区优先，失败时沿用 GPUI 输出。

#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
mod x11;

/// [左, 上, 宽, 高]，逻辑像素。
#[cfg(target_os = "linux")]
pub(super) fn work_area(compositor: &str, root_width: Option<f32>) -> Option<[f32; 4]> {
    match compositor {
        "Wayland" => wayland::probe().ok()?.area(),
        "X11" => x11::probe(root_width?),
        _ => None,
    }
}

#[derive(Default)]
struct WaylandGeometry {
    bounds: Option<(i32, i32)>,
    maximized: Option<(i32, i32)>,
    configured: bool,
}

fn initial_geometry<E>(
    mut roundtrip: impl FnMut(&mut WaylandGeometry) -> Result<(), E>,
) -> Result<WaylandGeometry, E> {
    let mut state = WaylandGeometry::default();
    for _ in 0..2 {
        state.configured = false;
        roundtrip(&mut state)?;
        if state.area().is_some() {
            break;
        }
    }
    Ok(state)
}

impl WaylandGeometry {
    fn area(&self) -> Option<[f32; 4]> {
        // xdg_surface.configure 完成一组事件。零尺寸表示合成器没有提供边界。
        if !self.configured {
            return None;
        }
        let (w, h) = yezi_core::window_size::client_work_area(self.bounds, self.maximized)?;
        Some([0., 0., w as f32, h as f32])
    }
}

// _NET_WORKAREA 包含整个虚拟桌面，每个桌面一组坐标。先与目标显示器求交，再换算为 GPUI 逻辑像素。
fn monitor_area(monitor: [i32; 4], desktops: &[u32], desktop: u32, scale: f32) -> Option<[f32; 4]> {
    let area = desktops
        .chunks_exact(4)
        .nth(desktop as usize)
        .and_then(|r| r.try_into().ok());
    yezi_core::window_size::monitor_work_area(monitor, area, scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wayland_accepts_late_geometry_and_bounds_the_wait() {
        let mut calls = 0;
        let delayed = initial_geometry(|state| {
            calls += 1;
            state.configured = true;
            if calls == 2 {
                state.maximized = Some((1440, 820));
            }
            Ok::<_, ()>(())
        })
        .unwrap();
        assert_eq!(delayed.area(), Some([0., 0., 1440., 820.]));
        let mut calls = 0;
        let incomplete = initial_geometry(|state| {
            calls += 1;
            state.bounds = Some((1920, 1080));
            Ok::<_, ()>(())
        })
        .unwrap();
        assert_eq!(calls, 2);
        assert_eq!(incomplete.area(), None);
        assert!(initial_geometry(|_| Err("disconnected")).is_err());
    }

    #[test]
    fn wayland_waits_for_configure_and_uses_logical_client_area() {
        let mut geometry = WaylandGeometry {
            bounds: Some((1440, 900)),
            ..Default::default()
        };
        assert_eq!(geometry.area(), None);
        geometry.configured = true;
        assert_eq!(geometry.area(), Some([0., 0., 1440., 900.]));
        geometry.maximized = Some((1440, 820));
        assert_eq!(geometry.area(), Some([0., 0., 1440., 820.]));
        geometry.bounds = Some((0, 0));
        assert_eq!(geometry.area(), Some([0., 0., 1440., 820.]));
        geometry.maximized = None;
        assert_eq!(geometry.area(), None);
    }

    #[test]
    fn x11_clips_current_desktop_to_one_monitor_before_scaling() {
        let areas = [0, 0, 5760, 1800, 0, 60, 5760, 1640];
        assert_eq!(
            monitor_area([2880, 0, 2880, 1800], &areas, 1, 2.),
            Some([1440., 30., 1440., 820.])
        );
        assert_eq!(
            monitor_area([0, 0, 1440, 900], &[], 0, 1.),
            Some([0., 0., 1440., 900.])
        );
        assert_eq!(monitor_area([0, 0, 1440, 900], &[0, 0, 0, 0], 0, 1.), None);
    }
}
