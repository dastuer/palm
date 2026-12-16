//! Zero-dependency pure-Rust Edge WebView2 COM host for the Windows tray popover window.
//!
//! Directly loads the system-installed `EmbeddedBrowserWebView.dll` (Evergreen Edge WebView2
//! Runtime preinstalled on Windows 10/11) via `LoadLibraryW` + `CreateWebViewEnvironmentWithOptionsInternal`.
//! No `WebView2Loader.dll`, no MSVC `.lib`, and compiles cleanly with both MSVC and `x86_64-pc-windows-gnu`.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering, fence};

use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HWND, RECT};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegOpenKeyExW,
    RegQueryValueExW,
};
use windows_sys::core::{GUID, HRESULT};

use crate::desktop;

const S_OK: HRESULT = 0;
const E_NOINTERFACE: HRESULT = 0x8000_4002u32 as i32;

const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
const IID_ICOREWEBVIEW2_CONTROLLER2: GUID = GUID::from_u128(0xc979903e_d4ca_4228_92eb_47ee3fa96eab);
const IID_ENV_COMPLETED: GUID = GUID::from_u128(0x4e8a3389_c9d8_4bd2_b6b5_124fee6cc14d);
const IID_CTRL_COMPLETED: GUID = GUID::from_u128(0x6c4819f3_c9b7_4260_8127_c9f5bde7f68c);
const IID_WEB_MSG_RECEIVED: GUID = GUID::from_u128(0x57213f19_00e6_49fa_8e07_898ea01ecbd2);
const IID_NEW_WINDOW_REQ: GUID = GUID::from_u128(0xd4c185fe_c81c_4989_97af_2d3fa7ab5651);
const IID_FOCUS_CHANGED: GUID = GUID::from_u128(0x05ea24bd_6452_4926_9014_4b82b498135d);
const IID_PROCESS_FAILED: GUID = GUID::from_u128(0x79e0aea4_990b_42d9_aa1d_0fcc2e5bc7f1);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct WebView2Color {
    pub a: u8,
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[repr(C)]
struct IUnknownVTable {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct ICoreWebView2EnvironmentVTable {
    base: IUnknownVTable,
    create_controller: unsafe extern "system" fn(*mut c_void, HWND, *mut c_void) -> HRESULT,
}

#[repr(C)]
struct ICoreWebView2ControllerVTable {
    base: IUnknownVTable,
    get_is_visible: usize,
    put_is_visible: unsafe extern "system" fn(*mut c_void, i32) -> HRESULT,
    get_bounds: usize,
    put_bounds: unsafe extern "system" fn(*mut c_void, RECT) -> HRESULT,
    get_zoom_factor: usize,
    put_zoom_factor: usize,
    add_zoom_factor_changed: usize,
    remove_zoom_factor_changed: usize,
    set_bounds_and_zoom_factor: usize,
    move_focus: unsafe extern "system" fn(*mut c_void, i32) -> HRESULT,
    add_move_focus_requested: usize,
    remove_move_focus_requested: usize,
    add_got_focus: usize,
    remove_got_focus: usize,
    add_lost_focus: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    remove_lost_focus: usize,
    add_accelerator_key_pressed: usize,
    remove_accelerator_key_pressed: usize,
    get_parent_window: usize,
    put_parent_window: usize,
    notify_parent_window_position_changed: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    close: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    get_core_webview2: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct ICoreWebView2Controller2VTable {
    base: ICoreWebView2ControllerVTable,
    get_default_background_color: usize,
    put_default_background_color:
        unsafe extern "system" fn(*mut c_void, WebView2Color) -> HRESULT,
}

#[repr(C)]
struct ICoreWebView2VTable {
    base: IUnknownVTable,
    get_settings: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    get_source: usize,
    navigate: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    navigate_to_string: usize,
    add_navigation_starting: usize,
    remove_navigation_starting: usize,
    add_content_loading: usize,
    remove_content_loading: usize,
    add_source_changed: usize,
    remove_source_changed: usize,
    add_history_changed: usize,
    remove_history_changed: usize,
    add_navigation_completed: usize,
    remove_navigation_completed: usize,
    add_frame_navigation_starting: usize,
    remove_frame_navigation_starting: usize,
    add_frame_navigation_completed: usize,
    remove_frame_navigation_completed: usize,
    add_script_dialog_opening: usize,
    remove_script_dialog_opening: usize,
    add_permission_requested: usize,
    remove_permission_requested: usize,
    add_process_failed:
        unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    remove_process_failed: usize,
    add_script_to_execute_on_document_created: usize,
    remove_script_to_execute_on_document_created: usize,
    execute_script: usize,
    capture_preview: usize,
    reload: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    post_web_message_as_json: usize,
    post_web_message_as_string: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    add_web_message_received:
        unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
    remove_web_message_received: usize,
    call_dev_tools_protocol_method: usize,
    get_browser_process_id: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    get_can_go_back: usize,
    get_can_go_forward: usize,
    go_back: usize,
    go_forward: usize,
    get_dev_tools_protocol_event_receiver: usize,
    stop: usize,
    add_new_window_requested:
        unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT,
}

#[repr(C)]
struct ICoreWebView2SettingsVTable {
    base: IUnknownVTable,
    get_is_script_enabled: usize,
    put_is_script_enabled: unsafe extern "system" fn(*mut c_void, i32) -> HRESULT,
    get_is_web_message_enabled: usize,
    put_is_web_message_enabled: unsafe extern "system" fn(*mut c_void, i32) -> HRESULT,
    get_are_default_script_dialogs_enabled: usize,
    put_are_default_script_dialogs_enabled: unsafe extern "system" fn(*mut c_void, i32) -> HRESULT,
    get_is_status_bar_enabled: usize,
    put_is_status_bar_enabled: unsafe extern "system" fn(*mut c_void, i32) -> HRESULT,
    get_are_dev_tools_enabled: usize,
    put_are_dev_tools_enabled: unsafe extern "system" fn(*mut c_void, i32) -> HRESULT,
    get_are_default_context_menus_enabled: usize,
    put_are_default_context_menus_enabled: unsafe extern "system" fn(*mut c_void, i32) -> HRESULT,
    get_are_host_objects_allowed: usize,
    put_are_host_objects_allowed: usize,
    get_is_zoom_control_enabled: usize,
    put_is_zoom_control_enabled: unsafe extern "system" fn(*mut c_void, i32) -> HRESULT,
}

#[repr(C)]
struct ICoreWebView2WebMessageReceivedEventArgsVTable {
    base: IUnknownVTable,
    get_source: usize,
    get_web_message_as_json: usize,
    try_get_web_message_as_string:
        unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> HRESULT,
}

#[repr(C)]
struct ICoreWebView2NewWindowRequestedEventArgsVTable {
    base: IUnknownVTable,
    get_uri: unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> HRESULT,
    put_new_window: usize,
    get_new_window: usize,
    put_handled: unsafe extern "system" fn(*mut c_void, i32) -> HRESULT,
}

#[repr(C)]
struct ICoreWebView2ProcessFailedEventArgsVTable {
    base: IUnknownVTable,
    get_process_failed_kind: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
}

type CreateWebViewEnvInternalFn = unsafe extern "system" fn(
    bool,
    i32,
    *const u16,
    *mut c_void,
    *mut c_void,
) -> HRESULT;

fn guid_eq(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

fn wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn co_string_to_rust(ptr: *mut u16) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    while unsafe { *ptr.add(len) } != 0 {
        len += 1;
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
    let out = String::from_utf16_lossy(slice);
    unsafe { CoTaskMemFree(ptr as *const c_void) };
    Some(out)
}

unsafe fn com_add_ref(obj: *mut c_void) {
    if !obj.is_null() {
        let vt = unsafe { *(obj as *const *const IUnknownVTable) };
        unsafe { ((*vt).add_ref)(obj) };
    }
}

unsafe fn com_release(obj: *mut c_void) {
    if !obj.is_null() {
        let vt = unsafe { *(obj as *const *const IUnknownVTable) };
        unsafe { ((*vt).release)(obj) };
    }
}

/// Active WebView2 instance bound to a Win32 host window (STA thread-confined).
pub struct WebView2Instance {
    controller: *mut c_void,
    webview: *mut c_void,
}

impl WebView2Instance {
    pub fn set_bounds(&self, rect: RECT) {
        if self.controller.is_null() {
            return;
        }
        unsafe {
            let vt = *(self.controller as *const *const ICoreWebView2ControllerVTable);
            let _ = ((*vt).put_bounds)(self.controller, rect);
        }
    }

    pub fn set_visible(&self, visible: bool) {
        if self.controller.is_null() {
            return;
        }
        unsafe {
            let vt = *(self.controller as *const *const ICoreWebView2ControllerVTable);
            let _ = ((*vt).put_is_visible)(self.controller, if visible { 1 } else { 0 });
        }
    }

    pub fn notify_position_changed(&self) {
        if self.controller.is_null() {
            return;
        }
        unsafe {
            let vt = *(self.controller as *const *const ICoreWebView2ControllerVTable);
            let _ = ((*vt).notify_parent_window_position_changed)(self.controller);
        }
    }

    pub fn focus(&self) {
        if self.controller.is_null() {
            return;
        }
        unsafe {
            let vt = *(self.controller as *const *const ICoreWebView2ControllerVTable);
            let _ = ((*vt).move_focus)(self.controller, 0); // COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC
        }
    }

    pub fn set_background_color(&self, dark: bool) {
        if self.controller.is_null() {
            return;
        }
        // Matches console_ui.rs `body.popover` canvas and tray_win.rs `WM_PAINT` (#111318 / #F3F5F9).
        let color = if dark {
            WebView2Color {
                a: 255,
                r: 0x11,
                g: 0x13,
                b: 0x18,
            }
        } else {
            WebView2Color {
                a: 255,
                r: 0xF3,
                g: 0xF5,
                b: 0xF9,
            }
        };
        unsafe {
            let vt = *(self.controller as *const *const IUnknownVTable);
            let mut ctrl2: *mut c_void = std::ptr::null_mut();
            let hr = ((*vt).query_interface)(
                self.controller,
                &IID_ICOREWEBVIEW2_CONTROLLER2,
                &mut ctrl2,
            );
            if hr == S_OK && !ctrl2.is_null() {
                let vt2 = *(ctrl2 as *const *const ICoreWebView2Controller2VTable);
                let _ = ((*vt2).put_default_background_color)(ctrl2, color);
                com_release(ctrl2);
            }
        }
    }

    pub fn navigate(&self, url: &str) {
        if self.webview.is_null() {
            return;
        }
        let w = wide_nul(url);
        unsafe {
            let vt = *(self.webview as *const *const ICoreWebView2VTable);
            let _ = ((*vt).navigate)(self.webview, w.as_ptr());
        }
    }

    pub fn post_web_message_string(&self, msg: &str) {
        if self.webview.is_null() {
            return;
        }
        let w = wide_nul(msg);
        unsafe {
            let vt = *(self.webview as *const *const ICoreWebView2VTable);
            let _ = ((*vt).post_web_message_as_string)(self.webview, w.as_ptr());
        }
    }

    pub fn reload(&self) {
        if self.webview.is_null() {
            return;
        }
        unsafe {
            let vt = *(self.webview as *const *const ICoreWebView2VTable);
            let _ = ((*vt).reload)(self.webview);
        }
    }

    pub fn browser_process_id(&self) -> u32 {
        if self.webview.is_null() {
            return 0;
        }
        let mut pid: u32 = 0;
        unsafe {
            let vt = *(self.webview as *const *const ICoreWebView2VTable);
            if ((*vt).get_browser_process_id)(self.webview, &mut pid) == S_OK {
                pid
            } else {
                0
            }
        }
    }
}

impl Drop for WebView2Instance {
    fn drop(&mut self) {
        unsafe {
            if !self.controller.is_null() {
                let vt = *(self.controller as *const *const ICoreWebView2ControllerVTable);
                let _ = ((*vt).close)(self.controller);
                com_release(self.controller);
                self.controller = std::ptr::null_mut();
            }
            if !self.webview.is_null() {
                com_release(self.webview);
                self.webview = std::ptr::null_mut();
            }
        }
    }
}

pub struct WebView2Callbacks {
    pub on_ready: Box<dyn FnOnce(Result<WebView2Instance, String>)>,
    pub on_web_message: Box<dyn Fn(String)>,
    pub on_lost_focus: Box<dyn Fn()>,
    pub on_process_failed: Box<dyn Fn(u32)>,
}

// ---------------------------------------------------------------------------
// COM Event & Completion Handlers (all invoked on the STA Win32 UI thread)
// ---------------------------------------------------------------------------

#[repr(C)]
struct GenericHandlerVTable {
    base: IUnknownVTable,
    invoke: unsafe extern "system" fn(*mut c_void, isize, *mut c_void) -> HRESULT,
}

#[repr(C)]
struct WebMessageHandler {
    vtable: &'static GenericHandlerVTable,
    ref_count: AtomicU32,
    callback: Box<dyn Fn(String)>,
}

static WEB_MESSAGE_VTABLE: GenericHandlerVTable = GenericHandlerVTable {
    base: IUnknownVTable {
        query_interface: web_msg_qi,
        add_ref: web_msg_add_ref,
        release: web_msg_release,
    },
    invoke: web_msg_invoke,
};

unsafe extern "system" fn web_msg_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_NOINTERFACE;
    }
    let id = unsafe { &*riid };
    if guid_eq(id, &IID_IUNKNOWN) || guid_eq(id, &IID_WEB_MSG_RECEIVED) {
        unsafe {
            *ppv = this;
            web_msg_add_ref(this);
        }
        S_OK
    } else {
        unsafe { *ppv = std::ptr::null_mut() };
        E_NOINTERFACE
    }
}

unsafe extern "system" fn web_msg_add_ref(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this as *const WebMessageHandler) };
    obj.ref_count.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn web_msg_release(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this as *const WebMessageHandler) };
    let prev = obj.ref_count.fetch_sub(1, Ordering::Release);
    if prev == 1 {
        fence(Ordering::Acquire);
        unsafe { drop(Box::from_raw(this as *mut WebMessageHandler)) };
    }
    prev - 1
}

unsafe extern "system" fn web_msg_invoke(
    this: *mut c_void,
    _sender: isize,
    args: *mut c_void,
) -> HRESULT {
    if args.is_null() {
        return S_OK;
    }
    let obj = unsafe { &*(this as *const WebMessageHandler) };
    let vt = unsafe { *(args as *const *const ICoreWebView2WebMessageReceivedEventArgsVTable) };
    let mut raw: *mut u16 = std::ptr::null_mut();
    let hr = unsafe { ((*vt).try_get_web_message_as_string)(args, &mut raw) };
    if hr == S_OK
        && let Some(msg) = unsafe { co_string_to_rust(raw) }
    {
        (obj.callback)(msg);
    }
    S_OK
}

#[repr(C)]
struct NewWindowHandler {
    vtable: &'static GenericHandlerVTable,
    ref_count: AtomicU32,
}

static NEW_WINDOW_VTABLE: GenericHandlerVTable = GenericHandlerVTable {
    base: IUnknownVTable {
        query_interface: new_win_qi,
        add_ref: new_win_add_ref,
        release: new_win_release,
    },
    invoke: new_win_invoke,
};

unsafe extern "system" fn new_win_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_NOINTERFACE;
    }
    let id = unsafe { &*riid };
    if guid_eq(id, &IID_IUNKNOWN) || guid_eq(id, &IID_NEW_WINDOW_REQ) {
        unsafe {
            *ppv = this;
            new_win_add_ref(this);
        }
        S_OK
    } else {
        unsafe { *ppv = std::ptr::null_mut() };
        E_NOINTERFACE
    }
}

unsafe extern "system" fn new_win_add_ref(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this as *const NewWindowHandler) };
    obj.ref_count.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn new_win_release(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this as *const NewWindowHandler) };
    let prev = obj.ref_count.fetch_sub(1, Ordering::Release);
    if prev == 1 {
        fence(Ordering::Acquire);
        unsafe { drop(Box::from_raw(this as *mut NewWindowHandler)) };
    }
    prev - 1
}

unsafe extern "system" fn new_win_invoke(
    _this: *mut c_void,
    _sender: isize,
    args: *mut c_void,
) -> HRESULT {
    if args.is_null() {
        return S_OK;
    }
    let vt = unsafe { *(args as *const *const ICoreWebView2NewWindowRequestedEventArgsVTable) };
    let _ = unsafe { ((*vt).put_handled)(args, 1) };
    let mut raw: *mut u16 = std::ptr::null_mut();
    let hr = unsafe { ((*vt).get_uri)(args, &mut raw) };
    if hr == S_OK
        && let Some(uri) = unsafe { co_string_to_rust(raw) }
        && (uri.starts_with("http://") || uri.starts_with("https://"))
    {
        let _ = desktop::open_url_in_browser(&uri);
    }
    S_OK
}

#[repr(C)]
struct LostFocusHandler {
    vtable: &'static GenericHandlerVTable,
    ref_count: AtomicU32,
    callback: Box<dyn Fn()>,
}

static LOST_FOCUS_VTABLE: GenericHandlerVTable = GenericHandlerVTable {
    base: IUnknownVTable {
        query_interface: lost_focus_qi,
        add_ref: lost_focus_add_ref,
        release: lost_focus_release,
    },
    invoke: lost_focus_invoke,
};

unsafe extern "system" fn lost_focus_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_NOINTERFACE;
    }
    let id = unsafe { &*riid };
    if guid_eq(id, &IID_IUNKNOWN) || guid_eq(id, &IID_FOCUS_CHANGED) {
        unsafe {
            *ppv = this;
            lost_focus_add_ref(this);
        }
        S_OK
    } else {
        unsafe { *ppv = std::ptr::null_mut() };
        E_NOINTERFACE
    }
}

unsafe extern "system" fn lost_focus_add_ref(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this as *const LostFocusHandler) };
    obj.ref_count.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn lost_focus_release(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this as *const LostFocusHandler) };
    let prev = obj.ref_count.fetch_sub(1, Ordering::Release);
    if prev == 1 {
        fence(Ordering::Acquire);
        unsafe { drop(Box::from_raw(this as *mut LostFocusHandler)) };
    }
    prev - 1
}

unsafe extern "system" fn lost_focus_invoke(
    this: *mut c_void,
    _sender: isize,
    _args: *mut c_void,
) -> HRESULT {
    let obj = unsafe { &*(this as *const LostFocusHandler) };
    (obj.callback)();
    S_OK
}

#[repr(C)]
struct ProcessFailedHandler {
    vtable: &'static GenericHandlerVTable,
    ref_count: AtomicU32,
    callback: Box<dyn Fn(u32)>,
}

static PROCESS_FAILED_VTABLE: GenericHandlerVTable = GenericHandlerVTable {
    base: IUnknownVTable {
        query_interface: proc_fail_qi,
        add_ref: proc_fail_add_ref,
        release: proc_fail_release,
    },
    invoke: proc_fail_invoke,
};

unsafe extern "system" fn proc_fail_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_NOINTERFACE;
    }
    let id = unsafe { &*riid };
    if guid_eq(id, &IID_IUNKNOWN) || guid_eq(id, &IID_PROCESS_FAILED) {
        unsafe {
            *ppv = this;
            proc_fail_add_ref(this);
        }
        S_OK
    } else {
        unsafe { *ppv = std::ptr::null_mut() };
        E_NOINTERFACE
    }
}

unsafe extern "system" fn proc_fail_add_ref(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this as *const ProcessFailedHandler) };
    obj.ref_count.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn proc_fail_release(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this as *const ProcessFailedHandler) };
    let prev = obj.ref_count.fetch_sub(1, Ordering::Release);
    if prev == 1 {
        fence(Ordering::Acquire);
        unsafe { drop(Box::from_raw(this as *mut ProcessFailedHandler)) };
    }
    prev - 1
}

unsafe extern "system" fn proc_fail_invoke(
    this: *mut c_void,
    _sender: isize,
    args: *mut c_void,
) -> HRESULT {
    let obj = unsafe { &*(this as *const ProcessFailedHandler) };
    let mut kind: u32 = 0;
    if !args.is_null() {
        let vt = unsafe { *(args as *const *const ICoreWebView2ProcessFailedEventArgsVTable) };
        let _ = unsafe { ((*vt).get_process_failed_kind)(args, &mut kind) };
    }
    (obj.callback)(kind);
    S_OK
}

struct InitPayload {
    parent_hwnd: HWND,
    initial_url: String,
    dark_mode: bool,
    callbacks: WebView2Callbacks,
}

#[repr(C)]
struct ControllerCompletedHandler {
    vtable: &'static GenericHandlerVTable,
    ref_count: AtomicU32,
    payload: Option<InitPayload>,
}

static CTRL_COMPLETED_VTABLE: GenericHandlerVTable = GenericHandlerVTable {
    base: IUnknownVTable {
        query_interface: ctrl_done_qi,
        add_ref: ctrl_done_add_ref,
        release: ctrl_done_release,
    },
    invoke: ctrl_done_invoke,
};

unsafe extern "system" fn ctrl_done_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_NOINTERFACE;
    }
    let id = unsafe { &*riid };
    if guid_eq(id, &IID_IUNKNOWN) || guid_eq(id, &IID_CTRL_COMPLETED) {
        unsafe {
            *ppv = this;
            ctrl_done_add_ref(this);
        }
        S_OK
    } else {
        unsafe { *ppv = std::ptr::null_mut() };
        E_NOINTERFACE
    }
}

unsafe extern "system" fn ctrl_done_add_ref(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this as *const ControllerCompletedHandler) };
    obj.ref_count.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn ctrl_done_release(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this as *const ControllerCompletedHandler) };
    let prev = obj.ref_count.fetch_sub(1, Ordering::Release);
    if prev == 1 {
        fence(Ordering::Acquire);
        unsafe { drop(Box::from_raw(this as *mut ControllerCompletedHandler)) };
    }
    prev - 1
}

unsafe extern "system" fn ctrl_done_invoke(
    this: *mut c_void,
    error_code: isize,
    controller: *mut c_void,
) -> HRESULT {
    let obj = unsafe { &mut *(this as *mut ControllerCompletedHandler) };
    let Some(payload) = obj.payload.take() else {
        return S_OK;
    };
    let hr = error_code as HRESULT;
    if hr != S_OK || controller.is_null() {
        (payload.callbacks.on_ready)(Err(format!(
            "CreateCoreWebView2Controller failed (hr=0x{:08x})",
            hr as u32
        )));
        return S_OK;
    }

    unsafe {
        com_add_ref(controller);
        let ctrl_vt = *(controller as *const *const ICoreWebView2ControllerVTable);
        let mut webview: *mut c_void = std::ptr::null_mut();
        let hr_wv = ((*ctrl_vt).get_core_webview2)(controller, &mut webview);
        if hr_wv != S_OK || webview.is_null() {
            com_release(controller);
            (payload.callbacks.on_ready)(Err(format!(
                "get_CoreWebView2 failed (hr=0x{:08x})",
                hr_wv as u32
            )));
            return S_OK;
        }
        // Note: `get_CoreWebView2` already AddRef'd `webview` per COM out-param rules.

        // Configure sleek native popover WebView2 settings (no status bar, no context menu, no zoom).
        let wv_vt = *(webview as *const *const ICoreWebView2VTable);
        let mut settings: *mut c_void = std::ptr::null_mut();
        if ((*wv_vt).get_settings)(webview, &mut settings) == S_OK && !settings.is_null() {
            let st_vt = *(settings as *const *const ICoreWebView2SettingsVTable);
            let _ = ((*st_vt).put_is_script_enabled)(settings, 1);
            let _ = ((*st_vt).put_is_web_message_enabled)(settings, 1);
            let _ = ((*st_vt).put_are_default_script_dialogs_enabled)(settings, 1);
            let _ = ((*st_vt).put_is_status_bar_enabled)(settings, 0);
            let _ = ((*st_vt).put_are_dev_tools_enabled)(
                settings,
                if cfg!(debug_assertions) { 1 } else { 0 },
            );
            let _ = ((*st_vt).put_are_default_context_menus_enabled)(settings, 0);
            let _ = ((*st_vt).put_is_zoom_control_enabled)(settings, 0);
            com_release(settings);
        }

        // Attach WebMessageReceived handler.
        let msg_handler = Box::into_raw(Box::new(WebMessageHandler {
            vtable: &WEB_MESSAGE_VTABLE,
            ref_count: AtomicU32::new(1),
            callback: payload.callbacks.on_web_message,
        })) as *mut c_void;
        let mut tok: i64 = 0;
        let _ = ((*wv_vt).add_web_message_received)(webview, msg_handler, &mut tok);
        com_release(msg_handler);

        // Attach NewWindowRequested handler (open external links in user's default browser).
        let new_win_handler = Box::into_raw(Box::new(NewWindowHandler {
            vtable: &NEW_WINDOW_VTABLE,
            ref_count: AtomicU32::new(1),
        })) as *mut c_void;
        let mut tok2: i64 = 0;
        let _ = ((*wv_vt).add_new_window_requested)(webview, new_win_handler, &mut tok2);
        com_release(new_win_handler);

        // Attach LostFocus handler to support clicking outside the tray popover.
        let focus_handler = Box::into_raw(Box::new(LostFocusHandler {
            vtable: &LOST_FOCUS_VTABLE,
            ref_count: AtomicU32::new(1),
            callback: payload.callbacks.on_lost_focus,
        })) as *mut c_void;
        let mut tok3: i64 = 0;
        let _ = ((*ctrl_vt).add_lost_focus)(controller, focus_handler, &mut tok3);
        com_release(focus_handler);

        // Attach ProcessFailed handler so WebView2 renderer/browser crashes recover cleanly.
        let fail_handler = Box::into_raw(Box::new(ProcessFailedHandler {
            vtable: &PROCESS_FAILED_VTABLE,
            ref_count: AtomicU32::new(1),
            callback: payload.callbacks.on_process_failed,
        })) as *mut c_void;
        let mut tok4: i64 = 0;
        let _ = ((*wv_vt).add_process_failed)(webview, fail_handler, &mut tok4);
        com_release(fail_handler);

        let instance = WebView2Instance {
            controller,
            webview,
        };
        instance.set_background_color(payload.dark_mode);
        instance.set_visible(false);
        instance.navigate(&payload.initial_url);

        (payload.callbacks.on_ready)(Ok(instance));
    }

    S_OK
}

#[repr(C)]
struct EnvCompletedHandler {
    vtable: &'static GenericHandlerVTable,
    ref_count: AtomicU32,
    payload: Option<InitPayload>,
}

static ENV_COMPLETED_VTABLE: GenericHandlerVTable = GenericHandlerVTable {
    base: IUnknownVTable {
        query_interface: env_done_qi,
        add_ref: env_done_add_ref,
        release: env_done_release,
    },
    invoke: env_done_invoke,
};

unsafe extern "system" fn env_done_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_NOINTERFACE;
    }
    let id = unsafe { &*riid };
    if guid_eq(id, &IID_IUNKNOWN) || guid_eq(id, &IID_ENV_COMPLETED) {
        unsafe {
            *ppv = this;
            env_done_add_ref(this);
        }
        S_OK
    } else {
        unsafe { *ppv = std::ptr::null_mut() };
        E_NOINTERFACE
    }
}

unsafe extern "system" fn env_done_add_ref(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this as *const EnvCompletedHandler) };
    obj.ref_count.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn env_done_release(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this as *const EnvCompletedHandler) };
    let prev = obj.ref_count.fetch_sub(1, Ordering::Release);
    if prev == 1 {
        fence(Ordering::Acquire);
        unsafe { drop(Box::from_raw(this as *mut EnvCompletedHandler)) };
    }
    prev - 1
}

unsafe extern "system" fn env_done_invoke(
    this: *mut c_void,
    error_code: isize,
    env: *mut c_void,
) -> HRESULT {
    let obj = unsafe { &mut *(this as *mut EnvCompletedHandler) };
    let Some(payload) = obj.payload.take() else {
        return S_OK;
    };
    let hr = error_code as HRESULT;
    if hr != S_OK || env.is_null() {
        (payload.callbacks.on_ready)(Err(format!(
            "CreateCoreWebView2Environment failed (hr=0x{:08x})",
            hr as u32
        )));
        return S_OK;
    }

    let parent_hwnd = payload.parent_hwnd;
    let ctrl_handler_raw = Box::into_raw(Box::new(ControllerCompletedHandler {
        vtable: &CTRL_COMPLETED_VTABLE,
        ref_count: AtomicU32::new(1),
        payload: Some(payload),
    }));

    unsafe {
        let env_vt = *(env as *const *const ICoreWebView2EnvironmentVTable);
        let hr_ctrl = ((*env_vt).create_controller)(env, parent_hwnd, ctrl_handler_raw as *mut c_void);
        if hr_ctrl != S_OK
            && let Some(p) = (*ctrl_handler_raw).payload.take()
        {
            (p.callbacks.on_ready)(Err(format!(
                "CreateCoreWebView2Controller call failed (hr=0x{:08x})",
                hr_ctrl as u32
            )));
        }
        com_release(ctrl_handler_raw as *mut c_void);
    }
    S_OK
}

// ---------------------------------------------------------------------------
// Evergreen Edge WebView2 Runtime Discovery & Loading
// ---------------------------------------------------------------------------

fn read_reg_string(root: HKEY, subkey: &str, value_name: &str) -> Option<String> {
    let sk = wide_nul(subkey);
    let vn = wide_nul(value_name);
    let mut hkey: HKEY = std::ptr::null_mut();
    unsafe {
        if RegOpenKeyExW(root, sk.as_ptr(), 0, KEY_READ, &mut hkey) != ERROR_SUCCESS {
            return None;
        }
        let mut ty: u32 = 0;
        let mut bytes_len: u32 = 0;
        let rc = RegQueryValueExW(
            hkey,
            vn.as_ptr(),
            std::ptr::null(),
            &mut ty,
            std::ptr::null_mut(),
            &mut bytes_len,
        );
        if rc != ERROR_SUCCESS || bytes_len < 2 {
            RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u16; (bytes_len as usize).div_ceil(2)];
        let rc2 = RegQueryValueExW(
            hkey,
            vn.as_ptr(),
            std::ptr::null(),
            &mut ty,
            buf.as_mut_ptr() as *mut u8,
            &mut bytes_len,
        );
        RegCloseKey(hkey);
        if rc2 != ERROR_SUCCESS {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
        if s.is_empty() { None } else { Some(s) }
    }
}

fn arch_subdir() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "arm64"
    } else if cfg!(target_arch = "x86") {
        "x86"
    } else {
        "x64"
    }
}

fn parse_ver_tuple(s: &str) -> Option<Vec<u32>> {
    let parts: Option<Vec<u32>> = s.split('.').map(|p| p.parse::<u32>().ok()).collect();
    parts.filter(|v| v.len() >= 2)
}

fn scan_edge_app_dir(app_dir: &Path) -> Option<PathBuf> {
    let arch = arch_subdir();
    let rd = std::fs::read_dir(app_dir).ok()?;
    let mut candidates: Vec<(Vec<u32>, PathBuf)> = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(ver) = parse_ver_tuple(&name) else {
            continue;
        };
        let dll = entry
            .path()
            .join("EBWebView")
            .join(arch)
            .join("EmbeddedBrowserWebView.dll");
        if dll.is_file() {
            candidates.push((ver, dll));
        }
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    candidates.into_iter().next().map(|(_, p)| p)
}

fn find_embedded_webview_dll() -> Option<PathBuf> {
    let arch = arch_subdir();
    let webview2_guid = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

    let mut base_dirs: Vec<PathBuf> = Vec::new();
    for env_key in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
        if let Some(v) = std::env::var_os(env_key) {
            base_dirs.push(PathBuf::from(v).join("Microsoft").join("EdgeWebView").join("Application"));
        }
    }

    // 1. Official Registry `pv` version lookup for Evergreen WebView2 Runtime.
    let reg_queries: &[(HKEY, String)] = &[
        (
            HKEY_LOCAL_MACHINE,
            format!("SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients\\{webview2_guid}"),
        ),
        (
            HKEY_CURRENT_USER,
            format!("SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\{webview2_guid}"),
        ),
        (
            HKEY_LOCAL_MACHINE,
            format!("SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\{webview2_guid}"),
        ),
    ];
    for (root, subkey) in reg_queries {
        if let Some(pv) = read_reg_string(*root, subkey, "pv")
            && pv != "0.0.0.0"
        {
            for base in &base_dirs {
                let dll = base
                    .join(&pv)
                    .join("EBWebView")
                    .join(arch)
                    .join("EmbeddedBrowserWebView.dll");
                if dll.is_file() {
                    return Some(dll);
                }
            }
        }
    }

    // 2. Directory scan fallback across EdgeWebView and Edge installations.
    for base in &base_dirs {
        if let Some(dll) = scan_edge_app_dir(base) {
            return Some(dll);
        }
    }
    for env_key in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
        if let Some(v) = std::env::var_os(env_key) {
            let edge_app = PathBuf::from(v)
                .join("Microsoft")
                .join("Edge")
                .join("Application");
            if let Some(dll) = scan_edge_app_dir(&edge_app) {
                return Some(dll);
            }
        }
    }
    None
}

fn load_create_env_fn() -> Result<CreateWebViewEnvInternalFn, String> {
    static CACHED: OnceLock<Result<usize, String>> = OnceLock::new();
    let res = CACHED.get_or_init(|| {
        let Some(dll_path) = find_embedded_webview_dll() else {
            return Err("未检测到系统 Edge WebView2 Runtime".into());
        };
        let dll_w = wide_nul(&dll_path.to_string_lossy());
        // Match official WebView2Loader: resolve sibling DLLs from the EdgeWebView directory first.
        let module = unsafe {
            LoadLibraryExW(
                dll_w.as_ptr(),
                std::ptr::null_mut(),
                LOAD_WITH_ALTERED_SEARCH_PATH,
            )
        };
        if module.is_null() {
            return Err(format!("无法加载 {}", dll_path.display()));
        }
        let proc = unsafe {
            GetProcAddress(
                module,
                c"CreateWebViewEnvironmentWithOptionsInternal".as_ptr() as *const u8,
            )
        };
        match proc {
            Some(f) => Ok(f as usize),
            None => Err("EmbeddedBrowserWebView.dll 缺少入口点".into()),
        }
    });
    match res {
        Ok(addr) => Ok(unsafe { std::mem::transmute::<usize, CreateWebViewEnvInternalFn>(*addr) }),
        Err(e) => Err(e.clone()),
    }
}

/// Begin asynchronous WebView2 initialization on the current Win32 STA UI thread.
pub fn init_webview2_async(
    parent_hwnd: HWND,
    user_data_dir: &Path,
    initial_url: String,
    dark_mode: bool,
    callbacks: WebView2Callbacks,
) {
    let create_fn = match load_create_env_fn() {
        Ok(f) => f,
        Err(e) => {
            (callbacks.on_ready)(Err(e));
            return;
        }
    };

    let _ = std::fs::create_dir_all(user_data_dir);
    let udf_w = wide_nul(&user_data_dir.to_string_lossy());

    let env_handler_raw = Box::into_raw(Box::new(EnvCompletedHandler {
        vtable: &ENV_COMPLETED_VTABLE,
        ref_count: AtomicU32::new(1),
        payload: Some(InitPayload {
            parent_hwnd,
            initial_url,
            dark_mode,
            callbacks,
        }),
    }));

    // runtimeType = 0 (Installed Evergreen Edge WebView2 Runtime)
    let hr = unsafe {
        create_fn(
            true,
            0,
            udf_w.as_ptr(),
            std::ptr::null_mut(),
            env_handler_raw as *mut c_void,
        )
    };
    unsafe {
        if hr != S_OK
            && let Some(p) = (*env_handler_raw).payload.take()
        {
            (p.callbacks.on_ready)(Err(format!(
                "CreateWebViewEnvironmentWithOptionsInternal failed (hr=0x{:08x})",
                hr as u32
            )));
        }
        com_release(env_handler_raw as *mut c_void);
    }
}
