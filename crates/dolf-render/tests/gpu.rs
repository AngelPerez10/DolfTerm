//! GPU device, render targets and device-loss reporting (runs on WARP, no real GPU needed).
// unsafe is permitted in this crate only; see ARCHITECTURE.md section 9.
#![allow(unsafe_code)]

use dolf_render::testing::{images_match, read_png, write_png};
use dolf_render::{Gpu, GpuPreference, Offscreen, RenderError, RenderTarget, Surface};
use dolf_term::Rgb;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassExW,
    UnregisterClassW, WINDOW_EX_STYLE, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};
use windows::core::w;

#[test]
fn warp_device_is_created() {
    let g = Gpu::new(GpuPreference::Warp).unwrap();
    assert!(g.is_warp());
    g.check_device().unwrap();
}

#[test]
fn hardware_preference_yields_a_usable_device() {
    // Falls back to WARP on machines without a D3D11 GPU, so this never needs real hardware.
    let g = Gpu::new(GpuPreference::Hardware).unwrap();
    g.check_device().unwrap();
    let o = Offscreen::new(&g, 2, 2).unwrap();
    o.clear(&g, Rgb { r: 1, g: 2, b: 3 });
    assert_eq!(&o.read_rgba(&g).unwrap()[..4], &[1, 2, 3, 255]);
}

#[test]
fn offscreen_clear_reads_back() {
    let g = Gpu::new(GpuPreference::Warp).unwrap();
    let o = Offscreen::new(&g, 4, 2).unwrap();
    assert_eq!(o.size_px(), (4, 2));
    o.clear(
        &g,
        Rgb {
            r: 10,
            g: 20,
            b: 30,
        },
    );
    let px = o.read_rgba(&g).unwrap();
    assert_eq!(px.len(), 4 * 2 * 4);
    assert_eq!(&px[..4], &[10, 20, 30, 255]);
    assert!(
        px.as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [10, 20, 30, 255])
    );
}

#[test]
fn png_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("round_trip.png");
    let (w, h) = (3_u32, 2_u32);
    let rgba: Vec<u8> = (0..w * h * 4)
        .map(|i| u8::try_from(i * 7 % 256).unwrap())
        .collect();
    write_png(&path, w, h, &rgba).unwrap();
    let (rw, rh, back) = read_png(&path).unwrap();
    assert_eq!((rw, rh), (w, h));
    assert_eq!(back, rgba);
}

#[test]
fn images_match_honours_tolerance_and_budget() {
    let a = vec![100_u8; 4 * 4];
    let mut b = a.clone();
    b[0] = 103; // pixel 0 off by 3
    b[4] = 120; // pixel 1 off by 20
    assert!(images_match(&a, &a, 0, 0));
    assert!(!images_match(&a, &b, 3, 0));
    assert!(images_match(&a, &b, 3, 1));
    assert!(images_match(&a, &b, 20, 0));
    assert!(!images_match(&a, &b[..8], 255, 4));
}

#[test]
fn simulated_device_loss_is_reported() {
    let g = Gpu::new(GpuPreference::Warp).unwrap();
    g.simulate_device_lost();
    assert!(matches!(g.check_device(), Err(RenderError::DeviceLost)));
}

extern "system" fn test_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: forwards the arguments the system passed to this window procedure unchanged.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[test]
fn surface_resize_to_zero_is_a_no_op() {
    let class = w!("DolfRenderTestSurfaceWindow");
    // SAFETY: a null module name returns the handle of the test executable.
    let instance = unsafe { GetModuleHandleW(None) }.unwrap();
    let wc = WNDCLASSEXW {
        cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap(),
        lpfnWndProc: Some(test_wndproc),
        hInstance: instance.into(),
        lpszClassName: class,
        ..Default::default()
    };
    // SAFETY: `wc` is fully initialised and its class name is a static wide string.
    assert_ne!(unsafe { RegisterClassExW(&raw const wc) }, 0);
    // SAFETY: the class was registered above; the window is never shown (no WS_VISIBLE).
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            w!("dolf-render test"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            64,
            64,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }
    .unwrap();

    {
        let g = Gpu::new(GpuPreference::Warp).unwrap();
        let mut s = Surface::for_window(&g, hwnd.0 as isize, 64, 64).unwrap();
        assert_eq!(s.size_px(), (64, 64));
        assert_ne!(s.waitable(), 0);
        s.resize(&g, 0, 0).unwrap();
        assert_eq!(s.size_px(), (64, 64));
        s.resize(&g, 0, 32).unwrap();
        assert_eq!(s.size_px(), (64, 64));
        s.resize(&g, 96, 48).unwrap();
        assert_eq!(s.size_px(), (96, 48));
        s.present().unwrap();
    }

    // SAFETY: the window belongs to this thread and the surface using it was dropped above.
    unsafe { DestroyWindow(hwnd) }.unwrap();
    // SAFETY: the only window of the class was destroyed just above.
    unsafe { UnregisterClassW(class, Some(instance.into())) }.unwrap();
}
