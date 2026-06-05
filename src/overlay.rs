use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub(crate) struct OverlaySnapshot {
    pub(crate) visible: bool,
    pub(crate) recording: bool,
    pub(crate) level: f32,
    pub(crate) hotkey: String,
}

impl Default for OverlaySnapshot {
    fn default() -> Self {
        Self {
            visible: false,
            recording: false,
            level: 0.0,
            hotkey: String::new(),
        }
    }
}

#[cfg(windows)]
mod native {
    use std::ffi::c_void;
    use std::fs;
    use std::mem::{size_of, zeroed};
    use std::ptr::{copy_nonoverlapping, null, null_mut};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::thread;

    use fontdue::{Font, FontSettings};
    use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
        CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC,
        HGDIOBJ, ReleaseDC, SelectObject,
    };
    use windows_sys::Win32::Media::{timeBeginPeriod, timeEndPeriod};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DispatchMessageW,
        GetMessageW, GetSystemMetrics, IDC_ARROW, KillTimer, LoadCursorW, MSG, PostQuitMessage,
        RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_SHOWNA, SetTimer, ShowWindow,
        TranslateMessage, ULW_ALPHA, UpdateLayeredWindow, WM_CREATE, WM_DESTROY, WM_ERASEBKGND,
        WM_NCCREATE, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };

    use super::OverlaySnapshot;
    use crate::logger;

    const WIDTH: i32 = 318;
    const HEIGHT: i32 = 64;
    const TIMER_ID: usize = 1;
    const TIMER_MS: u32 = 8;
    const WAVE_BARS: usize = 30;

    static OVERLAY: OnceLock<Arc<Mutex<OverlaySnapshot>>> = OnceLock::new();
    static STARTED: AtomicBool = AtomicBool::new(false);
    static ANIMATION: OnceLock<Mutex<AnimationState>> = OnceLock::new();
    static FONTS: OnceLock<FontAssets> = OnceLock::new();

    #[derive(Clone, Copy)]
    struct RectF {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    }

    #[derive(Clone, Copy)]
    struct Color {
        r: f32,
        g: f32,
        b: f32,
        a: f32,
    }

    struct Canvas {
        pixels: Vec<u8>,
    }

    struct FontAssets {
        regular: Option<Font>,
        bold: Option<Font>,
    }

    struct AnimationState {
        progress: f32,
        smoothed_level: f32,
        wave_samples: [f32; WAVE_BARS],
        wave_scroll: f32,
        wave_seed: u32,
        last_ms: u128,
        shown: bool,
        last_snapshot: OverlaySnapshot,
    }

    impl Default for AnimationState {
        fn default() -> Self {
            Self {
                progress: 0.0,
                smoothed_level: 0.0,
                wave_samples: [0.025; WAVE_BARS],
                wave_scroll: 0.0,
                wave_seed: 0x7a34_91d3,
                last_ms: current_millis(),
                shown: false,
                last_snapshot: OverlaySnapshot::default(),
            }
        }
    }

    pub(super) fn start(overlay: Arc<Mutex<OverlaySnapshot>>) {
        if STARTED.swap(true, Ordering::SeqCst) {
            return;
        }

        let _ = OVERLAY.set(overlay);
        thread::spawn(|| unsafe {
            if let Err(err) = run_window() {
                logger::error(format!("overlay window failed: {err}"));
            }
        });
    }

    unsafe fn run_window() -> Result<(), String> {
        let class_name = wide("CapsWriterNativeOverlay");
        let instance = unsafe { GetModuleHandleW(null()) } as HINSTANCE;
        if instance.is_null() {
            return Err("GetModuleHandleW returned null".to_owned());
        }

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: instance,
            lpszClassName: class_name.as_ptr(),
            hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
            ..unsafe { zeroed() }
        };

        let atom = unsafe { RegisterClassW(&wc) };
        if atom == 0 {
            logger::info("overlay class already registered or RegisterClassW returned 0");
        }

        let (x, y) = overlay_position();
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE,
                class_name.as_ptr(),
                wide("CapsWriter Overlay").as_ptr(),
                WS_POPUP,
                x,
                y,
                WIDTH,
                HEIGHT,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            )
        };

        if hwnd.is_null() {
            return Err("CreateWindowExW returned null".to_owned());
        }

        let high_resolution_timer = unsafe { timeBeginPeriod(1) == 0 };
        if high_resolution_timer {
            logger::info("overlay timer resolution set to 1ms");
        }

        unsafe {
            ShowWindow(hwnd, SW_HIDE);
            SetTimer(hwnd, TIMER_ID, TIMER_MS, None);
        }
        logger::info(format!(
            "overlay window created hwnd={hwnd:p} pos=({x},{y}) size={WIDTH}x{HEIGHT}"
        ));

        let mut msg: MSG = unsafe { zeroed() };
        while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        if high_resolution_timer {
            unsafe {
                timeEndPeriod(1);
            }
        }

        Ok(())
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_NCCREATE => {
                let _ = lparam as *const CREATESTRUCTW;
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_CREATE => 0,
            WM_ERASEBKGND => 1,
            WM_TIMER => {
                tick(hwnd);
                0
            }
            WM_DESTROY => {
                unsafe {
                    KillTimer(hwnd, TIMER_ID);
                    PostQuitMessage(0);
                }
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn tick(hwnd: HWND) {
        let snapshot = current_snapshot();
        let Ok(mut animation) = animation().lock() else {
            return;
        };

        let now = current_millis();
        let dt = ((now.saturating_sub(animation.last_ms)) as f32 / 1000.0).clamp(0.0, 0.033);
        animation.last_ms = now;

        if snapshot.visible {
            animation.last_snapshot = snapshot.clone();
        } else if animation.progress > 0.01 {
            animation.last_snapshot.recording = false;
        }

        let target = if snapshot.visible { 1.0 } else { 0.0 };
        let duration = if snapshot.visible { 0.42 } else { 0.30 };
        animation.progress = move_towards(animation.progress, target, dt / duration);

        let target_level = if snapshot.visible {
            snapshot.level.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let level_blend = if target_level > animation.smoothed_level {
            0.48
        } else {
            0.14
        };
        animation.smoothed_level += (target_level - animation.smoothed_level) * level_blend;
        let active = snapshot.visible || animation.progress > 0.01;
        let wave_level = animation.smoothed_level;
        update_wave_samples(&mut animation, active, snapshot.recording, wave_level, dt);

        let eased = ease_out_cubic(animation.progress);

        unsafe {
            if active {
                if !animation.shown {
                    ShowWindow(hwnd, SW_SHOWNA);
                    animation.shown = true;
                    logger::info(format!(
                        "overlay shown recording={} hotkey={} level={:.3}",
                        snapshot.recording, snapshot.hotkey, snapshot.level
                    ));
                }

                let (x, base_y) = overlay_position();
                let y = base_y + ((1.0 - eased) * 16.0) as i32;
                render_layer(
                    hwnd,
                    x,
                    y,
                    &animation.last_snapshot,
                    eased,
                    animation.smoothed_level,
                    &animation.wave_samples,
                    animation.wave_scroll,
                );
            } else if animation.shown {
                ShowWindow(hwnd, SW_HIDE);
                animation.shown = false;
                animation.smoothed_level = 0.0;
                animation.wave_samples = [0.025; WAVE_BARS];
                animation.wave_scroll = 0.0;
                logger::info("overlay hidden");
            }
        }
    }

    unsafe fn render_layer(
        hwnd: HWND,
        x: i32,
        y: i32,
        snapshot: &OverlaySnapshot,
        progress: f32,
        level: f32,
        wave_samples: &[f32; WAVE_BARS],
        wave_scroll: f32,
    ) {
        let mut canvas = Canvas::new();
        draw_capsule(
            &mut canvas,
            snapshot,
            progress,
            level,
            wave_samples,
            wave_scroll,
        );
        canvas.multiply_alpha(progress);

        let screen_dc = unsafe { GetDC(null_mut()) };
        if screen_dc.is_null() {
            return;
        }
        let mem_dc = unsafe { CreateCompatibleDC(screen_dc) };
        if mem_dc.is_null() {
            unsafe { ReleaseDC(null_mut(), screen_dc) };
            return;
        }

        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = WIDTH;
        bmi.bmiHeader.biHeight = -HEIGHT;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut c_void = null_mut();
        let bitmap =
            unsafe { CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0) };
        if bitmap.is_null() || bits.is_null() {
            unsafe {
                DeleteDC(mem_dc);
                ReleaseDC(null_mut(), screen_dc);
            }
            return;
        }

        unsafe {
            copy_nonoverlapping(canvas.pixels.as_ptr(), bits as *mut u8, canvas.pixels.len());
        }
        let old = unsafe { SelectObject(mem_dc, bitmap as HGDIOBJ) };

        let dst = POINT { x, y };
        let size = SIZE {
            cx: WIDTH,
            cy: HEIGHT,
        };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };

        unsafe {
            UpdateLayeredWindow(
                hwnd, screen_dc, &dst, &size, mem_dc, &src, 0, &blend, ULW_ALPHA,
            );
            SelectObject(mem_dc, old);
            DeleteObject(bitmap as HGDIOBJ);
            DeleteDC(mem_dc);
            ReleaseDC(null_mut(), screen_dc);
        }
    }

    fn draw_capsule(
        canvas: &mut Canvas,
        snapshot: &OverlaySnapshot,
        progress: f32,
        level: f32,
        wave_samples: &[f32; WAVE_BARS],
        wave_scroll: f32,
    ) {
        let eased = ease_out_cubic(progress);
        let scale = 0.982 + eased * 0.018;
        let body_w = 274.0 * scale;
        let body_h = 40.0 * scale;
        let body = RectF {
            x: (WIDTH as f32 - body_w) / 2.0,
            y: (HEIGHT as f32 - body_h) / 2.0,
            w: body_w,
            h: body_h,
        };
        let radius = body.h / 2.0;
        let level = level.clamp(0.0, 1.0);
        let now = current_millis() as f32;
        let breathing = if snapshot.recording {
            ((now / 430.0).sin() * 0.5 + 0.5) * (0.10 + level * 0.20)
        } else {
            0.0
        };
        let glow = if snapshot.recording {
            0.42 + level * 0.40 + breathing
        } else {
            0.24
        };

        draw_round_rect(
            canvas,
            body.expand(14.0, 9.0),
            radius + 9.0,
            rgba(102, 40, 164, 0.045 * glow),
        );
        draw_round_rect(
            canvas,
            body.expand(8.0, 5.5),
            radius + 5.5,
            rgba(154, 58, 218, 0.070 * glow),
        );
        draw_round_rect(
            canvas,
            body.expand(4.0, 3.0),
            radius + 3.0,
            rgba(216, 106, 255, 0.095 * glow),
        );
        draw_round_rect(
            canvas,
            body.expand(1.35, 1.35),
            radius + 1.35,
            rgba(226, 148, 255, 0.48 * glow),
        );
        draw_round_rect(
            canvas,
            body.expand(0.55, 0.55),
            radius + 0.55,
            rgba(255, 224, 255, 0.22 * glow),
        );
        draw_round_rect(canvas, body, radius, rgba(3, 3, 10, 0.98));
        draw_round_rect(
            canvas,
            body.inset(1.2, 1.2),
            radius - 1.2,
            rgba(7, 6, 17, 0.98),
        );
        draw_round_rect(
            canvas,
            RectF {
                x: body.x + 12.0,
                y: body.y + 4.2,
                w: body.w - 24.0,
                h: 0.8,
            },
            0.8,
            rgba(255, 222, 255, 0.06 + 0.055 * glow),
        );

        let dot_x = body.x + 26.0;
        let dot_y = body.y + body.h / 2.0;
        let pulse = ((now / 255.0).sin() * 0.5 + 0.5) * level;
        draw_circle(
            canvas,
            dot_x,
            dot_y,
            9.2 + pulse * 1.45,
            rgba(132, 58, 186, 0.33 + level * 0.10),
        );
        draw_circle(
            canvas,
            dot_x,
            dot_y,
            4.35 + level * 1.20,
            if snapshot.recording {
                mix_color(rgba(166, 92, 232, 0.96), rgba(255, 216, 255, 0.98), level)
            } else {
                rgba(139, 110, 164, 0.86)
            },
        );

        let status = if snapshot.recording {
            "正在聆听"
        } else {
            "识别完成"
        };
        draw_text(
            canvas,
            status,
            body.x + 48.0,
            body.y + 16.0,
            12.2,
            true,
            rgba(250, 245, 255, 0.97),
        );
        draw_text(
            canvas,
            if snapshot.hotkey.is_empty() {
                "CapsWriter"
            } else {
                &snapshot.hotkey
            },
            body.x + 48.0,
            body.y + 29.5,
            8.0,
            false,
            rgba(188, 158, 211, 0.88),
        );

        draw_wave(
            canvas,
            body,
            snapshot.recording,
            level,
            wave_samples,
            wave_scroll,
        );
    }

    fn update_wave_samples(
        animation: &mut AnimationState,
        active: bool,
        recording: bool,
        level: f32,
        dt: f32,
    ) {
        let speed = if recording { 31.0 } else { 18.0 };
        animation.wave_scroll += dt * speed;
        while animation.wave_scroll >= 1.0 {
            animation.wave_scroll -= 1.0;
            animation.wave_samples.copy_within(1.., 0);
            animation.wave_samples[WAVE_BARS - 1] =
                next_wave_sample(animation, active, recording, level);
        }

        if !active {
            for sample in &mut animation.wave_samples {
                *sample *= 0.84;
            }
        } else if !recording {
            for sample in &mut animation.wave_samples {
                *sample = (*sample * 0.92).max(0.018);
            }
        }
    }

    fn next_wave_sample(
        animation: &mut AnimationState,
        active: bool,
        recording: bool,
        level: f32,
    ) -> f32 {
        if !active {
            return 0.0;
        }

        let noise_a = next_noise(&mut animation.wave_seed);
        let noise_b = next_noise(&mut animation.wave_seed);
        let noise_c = next_noise(&mut animation.wave_seed);
        if recording {
            let level = level.clamp(0.0, 1.0).powf(0.56);
            let uneven = 0.18 + noise_a * 0.64 + noise_b.powf(3.0) * 0.24;
            let accent = if noise_c > 0.84 {
                ((noise_c - 0.84) / 0.16).powf(1.4) * 0.34
            } else {
                0.0
            };
            (0.045 + level * uneven + level * accent).clamp(0.025, 1.0)
        } else {
            (0.018 + noise_a * 0.018).clamp(0.0, 0.06)
        }
    }

    fn draw_wave(
        canvas: &mut Canvas,
        body: RectF,
        recording: bool,
        level: f32,
        wave_samples: &[f32; WAVE_BARS],
        wave_scroll: f32,
    ) {
        let bars = WAVE_BARS;
        let left = body.x + 135.0;
        let right = body.x + body.w - 24.0;
        let center_y = body.y + body.h / 2.0;
        let gap = (right - left).max(1.0) / bars as f32;
        let level = level.clamp(0.0, 1.0).powf(0.62);
        let color = if recording {
            mix_color(rgba(166, 91, 232, 0.86), rgba(255, 210, 255, 0.96), level)
        } else {
            rgba(132, 104, 158, 0.72)
        };

        for i in 0..bars {
            let sample = interpolated_wave_sample(wave_samples, wave_scroll, i);
            let center_bias = 1.0 - (((i as f32 / (bars - 1) as f32) - 0.5).abs() * 0.55);
            let idle = if recording { 0.055 } else { 0.025 };
            let amp = (idle + sample * 1.08) * center_bias;
            let h = 3.0 + amp * 23.0;
            let w = 1.45 + sample * 1.05;
            let x = left + i as f32 * gap;
            let bar_color = if recording {
                mix_color(color, rgba(255, 230, 255, 0.98), sample * 0.38)
            } else {
                color
            };
            draw_round_rect(
                canvas,
                RectF {
                    x,
                    y: center_y - h / 2.0,
                    w,
                    h,
                },
                w / 2.0,
                bar_color,
            );
        }
    }

    fn interpolated_wave_sample(samples: &[f32; WAVE_BARS], wave_scroll: f32, index: usize) -> f32 {
        let a = samples[index].clamp(0.0, 1.0);
        let b = samples.get(index + 1).copied().unwrap_or(a).clamp(0.0, 1.0);
        a + (b - a) * wave_scroll.clamp(0.0, 1.0)
    }

    fn next_noise(seed: &mut u32) -> f32 {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((*seed >> 8) as f32) / ((u32::MAX >> 8) as f32)
    }

    impl Canvas {
        fn new() -> Self {
            Self {
                pixels: vec![0; (WIDTH * HEIGHT * 4) as usize],
            }
        }

        fn blend(&mut self, x: i32, y: i32, color: Color, coverage: f32) {
            if x < 0 || y < 0 || x >= WIDTH || y >= HEIGHT {
                return;
            }

            let src_a = (color.a * coverage).clamp(0.0, 1.0);
            if src_a <= 0.0 {
                return;
            }

            let index = ((y * WIDTH + x) * 4) as usize;
            let inv = 1.0 - src_a;
            let src_r = color.r * src_a * 255.0;
            let src_g = color.g * src_a * 255.0;
            let src_b = color.b * src_a * 255.0;
            let src_a_u = src_a * 255.0;

            self.pixels[index] = (src_b + self.pixels[index] as f32 * inv).round() as u8;
            self.pixels[index + 1] = (src_g + self.pixels[index + 1] as f32 * inv).round() as u8;
            self.pixels[index + 2] = (src_r + self.pixels[index + 2] as f32 * inv).round() as u8;
            self.pixels[index + 3] = (src_a_u + self.pixels[index + 3] as f32 * inv)
                .round()
                .clamp(0.0, 255.0) as u8;
        }

        fn multiply_alpha(&mut self, opacity: f32) {
            let opacity = opacity.clamp(0.0, 1.0);
            for channel in &mut self.pixels {
                *channel = (*channel as f32 * opacity).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    impl RectF {
        fn expand(self, x: f32, y: f32) -> Self {
            Self {
                x: self.x - x,
                y: self.y - y,
                w: self.w + x * 2.0,
                h: self.h + y * 2.0,
            }
        }

        fn inset(self, x: f32, y: f32) -> Self {
            Self {
                x: self.x + x,
                y: self.y + y,
                w: self.w - x * 2.0,
                h: self.h - y * 2.0,
            }
        }
    }

    fn draw_round_rect(canvas: &mut Canvas, rect: RectF, radius: f32, color: Color) {
        let min_x = (rect.x - 2.0).floor() as i32;
        let max_x = (rect.x + rect.w + 2.0).ceil() as i32;
        let min_y = (rect.y - 2.0).floor() as i32;
        let max_y = (rect.y + rect.h + 2.0).ceil() as i32;
        let cx = rect.x + rect.w / 2.0;
        let cy = rect.y + rect.h / 2.0;
        let hx = rect.w / 2.0 - radius;
        let hy = rect.h / 2.0 - radius;

        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let qx = (px - cx).abs() - hx;
                let qy = (py - cy).abs() - hy;
                let ox = qx.max(0.0);
                let oy = qy.max(0.0);
                let outside = (ox * ox + oy * oy).sqrt();
                let inside = qx.max(qy).min(0.0);
                let distance = outside + inside - radius;
                let coverage = edge_coverage(distance);
                canvas.blend(x, y, color, coverage);
            }
        }
    }

    fn draw_circle(canvas: &mut Canvas, cx: f32, cy: f32, radius: f32, color: Color) {
        let min_x = (cx - radius - 2.0).floor() as i32;
        let max_x = (cx + radius + 2.0).ceil() as i32;
        let min_y = (cy - radius - 2.0).floor() as i32;
        let max_y = (cy + radius + 2.0).ceil() as i32;
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let dx = x as f32 + 0.5 - cx;
                let dy = y as f32 + 0.5 - cy;
                let distance = (dx * dx + dy * dy).sqrt() - radius;
                let coverage = edge_coverage(distance);
                canvas.blend(x, y, color, coverage);
            }
        }
    }

    fn edge_coverage(distance: f32) -> f32 {
        let aa = 0.82;
        ((aa - distance) / (aa * 2.0)).clamp(0.0, 1.0)
    }

    fn draw_text(
        canvas: &mut Canvas,
        text: &str,
        x: f32,
        baseline_y: f32,
        size: f32,
        bold: bool,
        color: Color,
    ) {
        let font = fonts().select(bold);
        let Some(font) = font else {
            return;
        };

        let mut pen_x = x;
        for ch in text.chars() {
            let (metrics, bitmap) = font.rasterize(ch, size);
            let glyph_x = pen_x + metrics.xmin as f32;
            let glyph_y = baseline_y - metrics.height as f32 - metrics.ymin as f32;
            for row in 0..metrics.height {
                for col in 0..metrics.width {
                    let alpha = bitmap[row * metrics.width + col] as f32 / 255.0;
                    canvas.blend(
                        (glyph_x + col as f32).round() as i32,
                        (glyph_y + row as f32).round() as i32,
                        color,
                        alpha,
                    );
                }
            }
            pen_x += metrics.advance_width;
        }
    }

    impl FontAssets {
        fn select(&self, bold: bool) -> Option<&Font> {
            if bold {
                self.bold.as_ref().or(self.regular.as_ref())
            } else {
                self.regular.as_ref().or(self.bold.as_ref())
            }
        }
    }

    fn fonts() -> &'static FontAssets {
        FONTS.get_or_init(|| FontAssets {
            regular: load_font(&[
                r"C:\Windows\Fonts\Deng.ttf",
                r"C:\Windows\Fonts\simhei.ttf",
                r"C:\Windows\Fonts\Arial.ttf",
            ]),
            bold: load_font(&[
                r"C:\Windows\Fonts\Dengb.ttf",
                r"C:\Windows\Fonts\simhei.ttf",
                r"C:\Windows\Fonts\Arialbd.ttf",
            ]),
        })
    }

    fn load_font(paths: &[&str]) -> Option<Font> {
        for path in paths {
            let Ok(bytes) = fs::read(path) else {
                continue;
            };
            if let Ok(font) = Font::from_bytes(bytes, FontSettings::default()) {
                return Some(font);
            }
        }
        None
    }

    fn animation() -> &'static Mutex<AnimationState> {
        ANIMATION.get_or_init(|| Mutex::new(AnimationState::default()))
    }

    fn current_snapshot() -> OverlaySnapshot {
        OVERLAY
            .get()
            .and_then(|overlay| overlay.lock().ok().map(|state| state.clone()))
            .unwrap_or_default()
    }

    fn overlay_position() -> (i32, i32) {
        unsafe {
            let screen_w = GetSystemMetrics(SM_CXSCREEN);
            let screen_h = GetSystemMetrics(SM_CYSCREEN);
            ((screen_w - WIDTH) / 2, (screen_h - HEIGHT - 42).max(0))
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn rgba(red: u8, green: u8, blue: u8, alpha: f32) -> Color {
        Color {
            r: red as f32 / 255.0,
            g: green as f32 / 255.0,
            b: blue as f32 / 255.0,
            a: alpha.clamp(0.0, 1.0),
        }
    }

    fn mix_color(from: Color, to: Color, amount: f32) -> Color {
        let amount = amount.clamp(0.0, 1.0);
        let channel = |a: f32, b: f32| a + (b - a) * amount;
        Color {
            r: channel(from.r, to.r),
            g: channel(from.g, to.g),
            b: channel(from.b, to.b),
            a: channel(from.a, to.a),
        }
    }

    fn move_towards(current: f32, target: f32, amount: f32) -> f32 {
        if current < target {
            (current + amount).min(target)
        } else {
            (current - amount).max(target)
        }
    }

    fn ease_out_cubic(value: f32) -> f32 {
        1.0 - (1.0 - value.clamp(0.0, 1.0)).powi(3)
    }

    fn current_millis() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or_default()
    }
}

#[cfg(windows)]
pub(crate) fn start_overlay_thread(overlay: Arc<Mutex<OverlaySnapshot>>) {
    native::start(overlay);
}

#[cfg(not(windows))]
pub(crate) fn start_overlay_thread(_overlay: Arc<Mutex<OverlaySnapshot>>) {}
