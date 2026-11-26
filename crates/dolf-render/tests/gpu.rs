//! GPU device, render targets and device-loss reporting (runs on WARP, no real GPU needed).
// unsafe is permitted in this crate only; see ARCHITECTURE.md section 9.
#![allow(unsafe_code)]

use dolf_render::testing::{images_match, read_png, write_png};
use dolf_render::{
    Color, Gpu, GpuPreference, Offscreen, RectF, RenderError, RenderTarget, Surface, TextSystem,
    UiRenderer,
};
use dolf_term::Rgb;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassExW,
    UnregisterClassW, WINDOW_EX_STYLE, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{HSTRING, PCWSTR, w};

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
    o.clear(&g, Rgb { r: 1, g: 2, b: 3 }).unwrap();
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
    )
    .unwrap();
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

/// A hidden top-level window owned by this test thread, with its own window class (tests run
/// in parallel, so each one registers a distinct class name).
struct TestWindow {
    class: HSTRING,
    instance: HINSTANCE,
    hwnd: HWND,
}

impl TestWindow {
    fn new(class_name: &str) -> TestWindow {
        let class = HSTRING::from(class_name);
        // SAFETY: a null module name returns the handle of the test executable.
        let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }
            .unwrap_or_else(|e| panic!("test window setup failed: {e}"))
            .into();
        let wc = WNDCLASSEXW {
            cbSize: u32::try_from(size_of::<WNDCLASSEXW>())
                .unwrap_or_else(|e| panic!("test window setup failed: {e}")),
            lpfnWndProc: Some(test_wndproc),
            hInstance: instance,
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        // SAFETY: `wc` is fully initialised; `class` outlives the registration (it is stored in
        // the returned value and the class is unregistered in `Drop`).
        assert_ne!(unsafe { RegisterClassExW(&raw const wc) }, 0);
        // SAFETY: the class was registered above; the window is never shown (no WS_VISIBLE).
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                &class,
                w!("dolf-render test"),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                64,
                64,
                None,
                None,
                Some(instance),
                None,
            )
        }
        .unwrap_or_else(|e| panic!("test window setup failed: {e}"));
        TestWindow {
            class,
            instance,
            hwnd,
        }
    }

    fn raw(&self) -> isize {
        self.hwnd.0 as isize
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        // SAFETY: the window belongs to this thread; surfaces using it are declared after it in
        // every test, so they are dropped first.
        let destroyed = unsafe { DestroyWindow(self.hwnd) };
        // SAFETY: the only window of the class was destroyed just above.
        let unregistered = unsafe { UnregisterClassW(&self.class, Some(self.instance)) };
        // Do not turn a failing test into an abort by panicking again while unwinding.
        if !std::thread::panicking() {
            destroyed.unwrap_or_else(|e| panic!("test window teardown failed: {e}"));
            unregistered.unwrap_or_else(|e| panic!("test window teardown failed: {e}"));
        }
    }
}

#[test]
fn surface_resize_to_zero_is_a_no_op() {
    let win = TestWindow::new("DolfRenderTestResizeZero");
    let g = Gpu::new(GpuPreference::Warp).unwrap();
    let mut s = Surface::for_window(&g, win.raw(), 64, 64).unwrap();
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

const E_INVALIDARG_BITS: u32 = 0x8007_0057;

#[test]
fn surface_with_zero_size_is_rejected() {
    let win = TestWindow::new("DolfRenderTestZeroSurface");
    let g = Gpu::new(GpuPreference::Warp).unwrap();
    for (w, h) in [(0, 0), (0, 64), (64, 0)] {
        assert!(matches!(
            Surface::for_window(&g, win.raw(), w, h),
            Err(RenderError::Hresult(E_INVALIDARG_BITS))
        ));
    }
}

#[test]
fn offscreen_with_zero_size_is_rejected() {
    let g = Gpu::new(GpuPreference::Warp).unwrap();
    assert!(matches!(
        Offscreen::new(&g, 0, 4),
        Err(RenderError::Hresult(E_INVALIDARG_BITS))
    ));
}

#[test]
fn targets_reject_a_different_gpu() {
    let a = Gpu::new(GpuPreference::Warp).unwrap();
    let b = Gpu::new(GpuPreference::Warp).unwrap();
    let o = Offscreen::new(&a, 2, 2).unwrap();
    assert!(matches!(
        o.clear(&b, Rgb { r: 1, g: 2, b: 3 }),
        Err(RenderError::Hresult(E_INVALIDARG_BITS))
    ));
    assert!(matches!(
        o.read_rgba(&b),
        Err(RenderError::Hresult(E_INVALIDARG_BITS))
    ));
    // The target still works with the device that created it.
    o.clear(&a, Rgb { r: 1, g: 2, b: 3 }).unwrap();
    assert_eq!(&o.read_rgba(&a).unwrap()[..4], &[1, 2, 3, 255]);

    let win = TestWindow::new("DolfRenderTestOtherGpu");
    let mut s = Surface::for_window(&a, win.raw(), 64, 64).unwrap();
    assert!(matches!(
        s.resize(&b, 80, 80),
        Err(RenderError::Hresult(E_INVALIDARG_BITS))
    ));
    assert_eq!(s.size_px(), (64, 64));
    assert!(s.has_target_view());
    s.resize(&a, 80, 80).unwrap();
    assert_eq!(s.size_px(), (80, 80));
}

#[test]
fn resize_recovers_a_lost_target_view_at_the_same_size() {
    let win = TestWindow::new("DolfRenderTestRecoverRtv");
    let g = Gpu::new(GpuPreference::Warp).unwrap();
    let mut s = Surface::for_window(&g, win.raw(), 64, 64).unwrap();
    assert!(s.has_target_view());
    s.simulate_lost_target_view();
    assert!(!s.has_target_view());
    // Same size as before: must not take the "nothing to do" shortcut.
    s.resize(&g, 64, 64).unwrap();
    assert!(s.has_target_view());
    assert_eq!(s.size_px(), (64, 64));
    // A zero size never recreates anything, even without a view.
    s.simulate_lost_target_view();
    s.resize(&g, 0, 0).unwrap();
    assert!(!s.has_target_view());
}

#[test]
fn surface_resizes_after_ui_draw() {
    let win = TestWindow::new("DolfRenderTestUiResize");
    let g = Gpu::new(GpuPreference::Warp).unwrap();
    let mut ui = UiRenderer::new(&g, &TextSystem::new().unwrap()).unwrap();
    let mut s = Surface::for_window(&g, win.raw(), 64, 64).unwrap();
    let rect = RectF {
        x: 0.0,
        y: 0.0,
        w: 8.0,
        h: 8.0,
    };
    for (w, h) in [(80, 48), (120, 90)] {
        ui.draw(&g, &s, 96, |c| c.fill_rect(rect, Color(0x00ff_ffff)))
            .unwrap();
        s.present().unwrap();
        // The UI's Direct2D bitmap on the back buffer must not block `ResizeBuffers`.
        s.resize(&g, w, h).unwrap();
        assert_eq!(s.size_px(), (w, h));
    }
    // Drawing after a resize targets the new buffers.
    ui.draw(&g, &s, 144, |c| c.fill_rect(rect, Color(0x00ff_ffff)))
        .unwrap();
    s.present().unwrap();
    // A surface without a render target view is rejected, as by the grid renderer.
    s.simulate_lost_target_view();
    assert!(matches!(
        ui.draw(&g, &s, 96, |_| {}),
        Err(RenderError::Hresult(E_INVALIDARG_BITS))
    ));
}
