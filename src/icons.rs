use core::ffi::c_void;
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Mutex;
use windows_sys::core::GUID;
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, SelectObject, BITMAP,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::UI::Controls::{ImageList_GetIcon, ILD_TRANSPARENT};
use windows_sys::Win32::UI::Shell::{
    SHGetFileInfoW, SHGetImageList, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SYSICONINDEX,
    SHIL_EXTRALARGE, SHIL_JUMBO,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

const IID_IIMAGE_LIST: GUID = GUID {
    data1: 0x46EB5926,
    data2: 0x582E,
    data3: 0x4017,
    data4: [0x9F, 0xDF, 0xE8, 0x99, 0x8D, 0xAA, 0x09, 0x50],
};

static ICON_CACHE: std::sync::OnceLock<Mutex<HashMap<String, Option<Vec<u8>>>>> =
    std::sync::OnceLock::new();

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Extracts the highest-quality Windows shell icon (256x256 JUMBO -> 48x48 -> 32x32) as PNG.
pub fn get_exe_icon_png(exe_path: &str) -> Option<Vec<u8>> {
    if exe_path.is_empty() {
        return None;
    }
    let cache = ICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(hit) = guard.get(exe_path) {
            return hit.clone();
        }
    }

    let png = extract_high_res_icon(exe_path);
    if let Ok(mut guard) = cache.lock() {
        guard.insert(exe_path.to_string(), png.clone());
    }
    png
}

fn extract_high_res_icon(exe_path: &str) -> Option<Vec<u8>> {
    unsafe {
        let _ = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let wide = to_wide(exe_path);

        // Try SHIL_JUMBO (256x256) then SHIL_EXTRALARGE (48x48)
        let mut sfi: SHFILEINFOW = std::mem::zeroed();
        let res = SHGetFileInfoW(
            wide.as_ptr(),
            FILE_ATTRIBUTE_NORMAL,
            &mut sfi,
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX,
        );
        if res != 0 {
            for size_flag in [SHIL_JUMBO, SHIL_EXTRALARGE] {
                let mut il: *mut c_void = std::ptr::null_mut();
                if SHGetImageList(size_flag as i32, &IID_IIMAGE_LIST, &mut il) >= 0 && !il.is_null() {
                    let hicon = ImageList_GetIcon(il as _, sfi.iIcon, ILD_TRANSPARENT);
                    // Release IImageList COM object
                    let vt = *(il as *const *const *const c_void);
                    let release: extern "system" fn(*mut c_void) -> u32 =
                        std::mem::transmute(*vt.add(2));
                    release(il);

                    if !hicon.is_null() {
                        let png = hicon_to_png(hicon);
                        DestroyIcon(hicon);
                        if png.is_some() {
                            return png;
                        }
                    }
                }
            }
        }

        // Fallback: standard 32x32 SHGFI_LARGEICON
        let mut sfi2: SHFILEINFOW = std::mem::zeroed();
        let res2 = SHGetFileInfoW(
            wide.as_ptr(),
            FILE_ATTRIBUTE_NORMAL,
            &mut sfi2,
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if res2 != 0 && !sfi2.hIcon.is_null() {
            let png = hicon_to_png(sfi2.hIcon);
            DestroyIcon(sfi2.hIcon);
            return png;
        }
        None
    }
}

unsafe fn hicon_to_png(hicon: HICON) -> Option<Vec<u8>> {
    let mut ii: ICONINFO = std::mem::zeroed();
    if GetIconInfo(hicon, &mut ii) == 0 {
        return None;
    }

    let mut bm: BITMAP = std::mem::zeroed();
    let ok_bm = !ii.hbmColor.is_null()
        && GetObjectW(
            ii.hbmColor,
            std::mem::size_of::<BITMAP>() as i32,
            &mut bm as *mut BITMAP as *mut _,
        ) != 0;

    let mut png_bytes = None;
    if ok_bm && bm.bmWidth > 0 && bm.bmHeight > 0 {
        let w = bm.bmWidth as u32;
        let h = bm.bmHeight as u32;
        let hdc = CreateCompatibleDC(std::ptr::null_mut());
        let old = SelectObject(hdc, ii.hbmColor);

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [std::mem::zeroed()],
        };

        let mut buf = vec![0u8; (w * h * 4) as usize];
        let lines = GetDIBits(
            hdc,
            ii.hbmColor,
            0,
            h,
            buf.as_mut_ptr() as *mut _,
            &mut bmi,
            DIB_RGB_COLORS,
        );
        SelectObject(hdc, old);
        DeleteDC(hdc);

        if lines > 0 {
            let any_alpha = buf.chunks_exact(4).any(|p| p[3] != 0);
            let mut nonzero_rgb = false;
            let mut rgba = Vec::with_capacity(buf.len());
            for p in buf.chunks_exact(4) {
                if p[0] | p[1] | p[2] != 0 {
                    nonzero_rgb = true;
                }
                rgba.push(p[2]);
                rgba.push(p[1]);
                rgba.push(p[0]);
                rgba.push(if any_alpha { p[3] } else { 255 });
            }

            if nonzero_rgb {
                // Trim transparent padding (fixes small icons Windows places in top-left of 256x256 SHIL_JUMBO).
                let (mut min_x, mut min_y) = (w, h);
                let (mut max_x, mut max_y) = (0u32, 0u32);
                for y in 0..h {
                    for x in 0..w {
                        let idx = ((y * w + x) * 4) as usize;
                        if rgba[idx + 3] > 12 {
                            if x < min_x { min_x = x; }
                            if y < min_y { min_y = y; }
                            if x > max_x { max_x = x; }
                            if y > max_y { max_y = y; }
                        }
                    }
                }

                let (final_w, final_h, final_rgba) = if min_x <= max_x && min_y <= max_y {
                    let bw = max_x - min_x + 1;
                    let bh = max_y - min_y + 1;
                    // Only re-center/crop if there's meaningful empty margin (>25% smaller than canvas).
                    if bw < w * 3 / 4 || bh < h * 3 / 4 {
                        let side = bw.max(bh);
                        let mut sq = vec![0u8; (side * side * 4) as usize];
                        let off_x = (side - bw) / 2;
                        let off_y = (side - bh) / 2;
                        for y in 0..bh {
                            for x in 0..bw {
                                let src_i = (((min_y + y) * w + (min_x + x)) * 4) as usize;
                                let dst_i = (((off_y + y) * side + (off_x + x)) * 4) as usize;
                                sq[dst_i..dst_i + 4].copy_from_slice(&rgba[src_i..src_i + 4]);
                            }
                        }
                        (side, side, sq)
                    } else {
                        (w, h, rgba)
                    }
                } else {
                    (w, h, rgba)
                };

                let mut out = Cursor::new(Vec::new());
                {
                    let mut encoder = png::Encoder::new(&mut out, final_w, final_h);
                    encoder.set_color(png::ColorType::Rgba);
                    encoder.set_depth(png::BitDepth::Eight);
                    if let Ok(mut writer) = encoder.write_header() {
                        let _ = writer.write_image_data(&final_rgba);
                    }
                }
                let bytes = out.into_inner();
                if !bytes.is_empty() {
                    png_bytes = Some(bytes);
                }
            }
        }
    }

    if !ii.hbmColor.is_null() {
        DeleteObject(ii.hbmColor);
    }
    if !ii.hbmMask.is_null() {
        DeleteObject(ii.hbmMask);
    }
    png_bytes
}
