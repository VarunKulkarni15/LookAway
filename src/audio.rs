use core::ffi::c_void;
use std::collections::HashSet;
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};

const CLSID_MM_DEVICE_ENUMERATOR: GUID = GUID {
    data1: 0xBCDE0395,
    data2: 0xE52F,
    data3: 0x467C,
    data4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
};
const IID_IMM_DEVICE_ENUMERATOR: GUID = GUID {
    data1: 0xA95664D2,
    data2: 0x9614,
    data3: 0x4F35,
    data4: [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
};
const IID_IAUDIO_SESSION_MANAGER2: GUID = GUID {
    data1: 0x77AA99A0,
    data2: 0x1BD6,
    data3: 0x484F,
    data4: [0x8B, 0xC7, 0x2C, 0x65, 0x4C, 0x9A, 0x9B, 0x6F],
};
const IID_IAUDIO_SESSION_CONTROL2: GUID = GUID {
    data1: 0xBFB7FF88,
    data2: 0x7239,
    data3: 0x4FC9,
    data4: [0x8F, 0xA2, 0x07, 0xC9, 0x50, 0xBE, 0x9C, 0x6D],
};
const IID_IAUDIO_METER_INFORMATION: GUID = GUID {
    data1: 0xC02216F6,
    data2: 0x8C67,
    data3: 0x4B5B,
    data4: [0x9D, 0x00, 0xD0, 0x08, 0xE7, 0x3E, 0x00, 0x64],
};

#[inline]
unsafe fn vtable_fn(obj: *mut c_void, slot: usize) -> *const c_void {
    let vt = *(obj as *const *const *const c_void);
    *vt.add(slot)
}

#[inline]
unsafe fn com_release(obj: *mut c_void) {
    if !obj.is_null() {
        let f: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(vtable_fn(obj, 2));
        f(obj);
    }
}

#[inline]
unsafe fn com_qi(obj: *mut c_void, iid: *const GUID) -> *mut c_void {
    let mut out: *mut c_void = std::ptr::null_mut();
    let f: extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 =
        std::mem::transmute(vtable_fn(obj, 0));
    if f(obj, iid, &mut out) >= 0 {
        out
    } else {
        std::ptr::null_mut()
    }
}

fn process_exe_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        if ok == 0 || len == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Returns unique executable paths of apps currently outputting audible sound (peak > 0.002).
pub fn get_active_audio_exes() -> Vec<String> {
    unsafe {
        let _ = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);

        let mut enumerator: *mut c_void = std::ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_MM_DEVICE_ENUMERATOR,
            std::ptr::null_mut(),
            CLSCTX_ALL,
            &IID_IMM_DEVICE_ENUMERATOR,
            &mut enumerator,
        );
        if hr < 0 || enumerator.is_null() {
            return Vec::new();
        }

        // IMMDeviceEnumerator::GetDefaultAudioEndpoint (slot 4): eRender=0, eConsole=0
        let get_default: extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> i32 =
            std::mem::transmute(vtable_fn(enumerator, 4));
        let mut device: *mut c_void = std::ptr::null_mut();
        if get_default(enumerator, 0, 0, &mut device) < 0 || device.is_null() {
            com_release(enumerator);
            return Vec::new();
        }

        // IMMDevice::Activate (slot 3)
        let activate: extern "system" fn(
            *mut c_void,
            *const GUID,
            u32,
            *mut c_void,
            *mut *mut c_void,
        ) -> i32 = std::mem::transmute(vtable_fn(device, 3));
        let mut mgr: *mut c_void = std::ptr::null_mut();
        if activate(device, &IID_IAUDIO_SESSION_MANAGER2, CLSCTX_ALL, std::ptr::null_mut(), &mut mgr) < 0
            || mgr.is_null()
        {
            com_release(device);
            com_release(enumerator);
            return Vec::new();
        }

        // IAudioSessionManager2::GetSessionEnumerator (slot 5)
        let get_sessions: extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
            std::mem::transmute(vtable_fn(mgr, 5));
        let mut sessions: *mut c_void = std::ptr::null_mut();
        if get_sessions(mgr, &mut sessions) < 0 || sessions.is_null() {
            com_release(mgr);
            com_release(device);
            com_release(enumerator);
            return Vec::new();
        }

        // IAudioSessionEnumerator::GetCount (slot 3), GetSession (slot 4)
        let get_count: extern "system" fn(*mut c_void, *mut i32) -> i32 =
            std::mem::transmute(vtable_fn(sessions, 3));
        let get_session: extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> i32 =
            std::mem::transmute(vtable_fn(sessions, 4));

        let mut count = 0i32;
        let _ = get_count(sessions, &mut count);

        let mut seen = HashSet::new();
        let mut out = Vec::new();

        for i in 0..count {
            let mut ctrl: *mut c_void = std::ptr::null_mut();
            if get_session(sessions, i, &mut ctrl) < 0 || ctrl.is_null() {
                continue;
            }

            // IAudioSessionControl::GetState (slot 3): 1 == AudioSessionStateActive
            let get_state: extern "system" fn(*mut c_void, *mut i32) -> i32 =
                std::mem::transmute(vtable_fn(ctrl, 3));
            let mut state = 0i32;
            let active = get_state(ctrl, &mut state) >= 0 && state == 1;

            if active {
                let meter = com_qi(ctrl, &IID_IAUDIO_METER_INFORMATION);
                let mut peak = 0.0_f32;
                if !meter.is_null() {
                    let get_peak: extern "system" fn(*mut c_void, *mut f32) -> i32 =
                        std::mem::transmute(vtable_fn(meter, 3));
                    let _ = get_peak(meter, &mut peak);
                    com_release(meter);
                }

                if peak > 0.0002 {
                    let ctrl2 = com_qi(ctrl, &IID_IAUDIO_SESSION_CONTROL2);
                    if !ctrl2.is_null() {
                        // IAudioSessionControl2::GetProcessId (slot 14)
                        let get_pid: extern "system" fn(*mut c_void, *mut u32) -> i32 =
                            std::mem::transmute(vtable_fn(ctrl2, 14));
                        let mut pid = 0u32;
                        if get_pid(ctrl2, &mut pid) >= 0 {
                            if let Some(exe) = process_exe_path(pid) {
                                let low = exe.to_lowercase();
                                if seen.insert(low) {
                                    out.push(exe);
                                }
                            }
                        }
                        com_release(ctrl2);
                    }
                }
            }
            com_release(ctrl);
        }

        com_release(sessions);
        com_release(mgr);
        com_release(device);
        com_release(enumerator);
        out
    }
}
