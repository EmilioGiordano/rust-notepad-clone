#![windows_subsystem = "windows"]

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateFontW, GetStockObject, HBRUSH, HFONT, WHITE_BRUSH};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, SetFocus, VK_BACK, VK_CONTROL};
use windows::Win32::UI::Shell::{FileOpenDialog, FileSaveDialog, IFileDialog, SIGDN_FILESYSPATH};
use windows::Win32::UI::Shell::{
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect,
    GetMessageW, GetParent, GetWindowLongPtrW, LoadCursorW, PostQuitMessage, RegisterClassW,
    SendMessageW, SetWindowLongPtrW, SetWindowTextW, ShowWindow, TranslateMessage, CS_HREDRAW,
    CS_VREDRAW, CW_USEDEFAULT, GWLP_USERDATA, GWLP_WNDPROC, HMENU, MSG, SW_SHOW, WM_CHAR,
    WM_COMMAND, WM_CREATE, WM_DESTROY, WM_KEYDOWN, WM_MOUSEWHEEL, WM_SETFOCUS, WM_SETFONT,
    WM_SIZE, WNDCLASSW, WNDPROC, WS_OVERLAPPEDWINDOW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IDC_ARROW, WS_CHILD, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};
use windows::Win32::UI::WindowsAndMessaging::{ES_AUTOVSCROLL, ES_LEFT, ES_MULTILINE, ES_WANTRETURN};
use windows::Win32::UI::Controls::{EM_GETSEL, EM_REPLACESEL, EM_SETSEL};

// Menu and Control IDs
const ID_EDIT_CONTROL: isize = 101;
const ID_MENU_OPEN: isize = 1001;
const ID_MENU_SAVE: isize = 1002;
const ID_MENU_SAVE_AS: isize = 1003;
const ID_MENU_EXIT: isize = 1004;

const MIN_FONT_SIZE: i32 = 8;
const MAX_FONT_SIZE: i32 = 72;

static mut ORIG_EDIT_PROC: Option<WNDPROC> = None;

struct AppState {
    edit_control: HWND,
    current_file: Option<PathBuf>,
    font: HFONT,
    font_size: i32,
}

fn main() -> windows::core::Result<()> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class_name = w!("NotepadUltralightWindowClass");

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: class_name,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: HBRUSH(GetStockObject(WHITE_BRUSH).0),
            ..Default::default()
        };

        let atom = RegisterClassW(&wc);
        if atom == 0 {
            let error = GetLastError();
            panic!("Could not register window class, error code: {:?}", error);
        }

        let main_window = CreateWindowExW(
            Default::default(),
            class_name,
            w!("Notepad Ultralight"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            800,
            600,
            None,
            create_menu(),
            instance,
            None,
        );

        if main_window.0 == 0 {
            let error = GetLastError();
            panic!(
                "Could not create main window, error code: {:?}",
                error
            );
        }

        ShowWindow(main_window, SW_SHOW);

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }

        Ok(())
    }
}

extern "system" fn wndproc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match message {
            WM_CREATE => {
                let instance = GetModuleHandleW(None).unwrap();
                let edit_style = windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(
                    (WS_CHILD | WS_VISIBLE | WS_VSCROLL | WS_TABSTOP).0
                        | (ES_MULTILINE as u32)
                        | (ES_AUTOVSCROLL as u32)
                        | (ES_WANTRETURN as u32)
                        | (ES_LEFT as u32),
                );
                let edit_control = CreateWindowExW(
                    Default::default(),
                    w!("EDIT"),
                    None,
                    edit_style,
                    0,
                    0,
                    0,
                    0,
                    window,
                    HMENU(ID_EDIT_CONTROL),
                    instance,
                    None,
                );

                let font = CreateFontW(
                    18,
                    0,
                    0,
                    0,
                    400,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    2,
                    0,
                    w!("Consolas"),
                );
                SendMessageW(
                    edit_control,
                    WM_SETFONT,
                    WPARAM(font.0 as _),
                    LPARAM(1),
                );

                let state = Box::new(AppState {
                    edit_control,
                    current_file: None,
                    font,
                    font_size: 18,
                });

                SetWindowLongPtrW(window, GWLP_USERDATA, Box::into_raw(state) as isize);

                // Subclass edit so we can handle Ctrl+Backspace and Ctrl+MouseWheel zoom
                let old_proc = SetWindowLongPtrW(
                    edit_control,
                    GWLP_WNDPROC,
                    edit_subclass_proc as *const () as isize,
                );
                ORIG_EDIT_PROC = Some(std::mem::transmute(old_proc));

                LRESULT(0)
            }
            WM_SIZE => {
                if let Some(state) = get_app_state(window) {
                    let mut rect = RECT::default();
                    GetClientRect(window, &mut rect);
                    windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                        state.edit_control,
                        None,
                        0,
                        0,
                        rect.right,
                        rect.bottom,
                        Default::default(),
                    )
                    .ok();
                }
                LRESULT(0)
            }
            WM_SETFOCUS => {
                if let Some(state) = get_app_state(window) {
                    SetFocus(state.edit_control);
                }
                LRESULT(0)
            }
            WM_COMMAND => {
                let command_id = wparam.0 as isize;
                match command_id {
                    ID_MENU_OPEN => handle_open(window),
                    ID_MENU_SAVE => handle_save(window, false),
                    ID_MENU_SAVE_AS => handle_save(window, true),
                    ID_MENU_EXIT => {
                        windows::Win32::UI::WindowsAndMessaging::DestroyWindow(window).ok();
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                if let Some(state_ptr) = get_app_state_ptr(window) {
                    let state = Box::from_raw(state_ptr);
                    windows::Win32::Graphics::Gdi::DeleteObject(state.font);
                }
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(window, message, wparam, lparam),
        }
    }
}

fn get_app_state_ptr(window: HWND) -> Option<*mut AppState> {
    let ptr = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) };
    if ptr == 0 {
        None
    } else {
        Some(ptr as *mut AppState)
    }
}

fn get_app_state(window: HWND) -> Option<&'static mut AppState> {
    get_app_state_ptr(window).map(|ptr| unsafe { &mut *ptr })
}

extern "system" fn edit_subclass_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        // Ctrl+Backspace sends WM_CHAR with 0x7F (DEL) - just eat it (we already handled in WM_KEYDOWN)
        if message == WM_CHAR && wparam.0 == 0x7F {
            return LRESULT(0);
        }
        // Ctrl+Backspace: handle in WM_KEYDOWN and delete one word
        if message == WM_KEYDOWN
            && wparam.0 == VK_BACK.0 as _
            && (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0
        {
            delete_word_left(hwnd);
            return LRESULT(0);
        }
        // Ctrl+Mouse wheel: zoom
        if message == WM_MOUSEWHEEL && (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 {
            let parent = GetParent(hwnd);
            if let Some(state) = get_app_state(parent) {
                let delta = (wparam.0 as i32) >> 16; // GET_WHEEL_DELTA_WPARAM
                let new_size = (state.font_size + if delta > 0 { 2 } else { -2 })
                    .clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
                if new_size != state.font_size {
                    let new_font = CreateFontW(
                        new_size,
                        0,
                        0,
                        0,
                        400,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        2,
                        0,
                        w!("Consolas"),
                    );
                    SendMessageW(hwnd, WM_SETFONT, WPARAM(new_font.0 as _), LPARAM(1));
                    windows::Win32::Graphics::Gdi::DeleteObject(state.font);
                    state.font = new_font;
                    state.font_size = new_size;
                }
            }
            return LRESULT(0);
        }

        if let Some(orig) = ORIG_EDIT_PROC {
            CallWindowProcW(orig, hwnd, message, wparam, lparam)
        } else {
            LRESULT(0)
        }
    }
}

fn is_whitespace(c: u16) -> bool {
    matches!(c, 0x20 | 0x09 | 0xA0 | 0x0D | 0x0A) // space, tab, NBSP, CR, LF
}

fn delete_word_left(edit_hwnd: HWND) {
    unsafe {
        // Use pointers so we get correct 32-bit positions (return value only gives 16-bit)
        let mut start_pos: u32 = 0;
        let mut end_pos: u32 = 0;
        SendMessageW(
            edit_hwnd,
            EM_GETSEL,
            WPARAM(&mut start_pos as *mut u32 as _),
            LPARAM(&mut end_pos as *mut u32 as _),
        );

        let len = windows::Win32::UI::WindowsAndMessaging::GetWindowTextLengthW(edit_hwnd) as usize;
        if len == 0 {
            return;
        }
        let cursor = (start_pos as usize).min(len);
        if cursor == 0 {
            return;
        }

        let mut buffer = vec![0u16; len + 1];
        windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(edit_hwnd, &mut buffer);
        let text = &buffer[..len];

        let mut word_start = cursor;
        while word_start > 0 && is_whitespace(text[word_start - 1]) {
            word_start -= 1;
        }
        while word_start > 0 && !is_whitespace(text[word_start - 1]) {
            word_start -= 1;
        }

        // Safety: if no whitespace found (whole line is one "word"), only delete one character
        if word_start == 0 && cursor > 0 {
            word_start = cursor - 1;
        }

        SendMessageW(
            edit_hwnd,
            EM_SETSEL,
            WPARAM(word_start as _),
            LPARAM(cursor as _),
        );
        static EMPTY_WIDE: [u16; 1] = [0];
        SendMessageW(
            edit_hwnd,
            EM_REPLACESEL,
            WPARAM(1),
            LPARAM(EMPTY_WIDE.as_ptr() as _),
        );
    }
}

fn create_menu() -> HMENU {
    unsafe {
        let menu = windows::Win32::UI::WindowsAndMessaging::CreateMenu().unwrap();
        let file_popup = windows::Win32::UI::WindowsAndMessaging::CreatePopupMenu().unwrap();

        windows::Win32::UI::WindowsAndMessaging::AppendMenuW(
            file_popup,
            Default::default(),
            ID_MENU_OPEN as usize,
            w!("Open...\tCtrl+O"),
        )
        .ok();
        windows::Win32::UI::WindowsAndMessaging::AppendMenuW(
            file_popup,
            Default::default(),
            ID_MENU_SAVE as usize,
            w!("Save\tCtrl+S"),
        )
        .ok();
        windows::Win32::UI::WindowsAndMessaging::AppendMenuW(
            file_popup,
            Default::default(),
            ID_MENU_SAVE_AS as usize,
            w!("Save As..."),
        )
        .ok();
        windows::Win32::UI::WindowsAndMessaging::AppendMenuW(
            file_popup,
            windows::Win32::UI::WindowsAndMessaging::MF_SEPARATOR,
            0,
            None,
        )
        .ok();
        windows::Win32::UI::WindowsAndMessaging::AppendMenuW(
            file_popup,
            Default::default(),
            ID_MENU_EXIT as usize,
            w!("Exit"),
        )
        .ok();

        windows::Win32::UI::WindowsAndMessaging::AppendMenuW(
            menu,
            windows::Win32::UI::WindowsAndMessaging::MF_POPUP,
            file_popup.0 as usize,
            w!("&File"),
        )
        .ok();

        menu
    }
}

fn handle_open(window: HWND) {
    if let Ok(dialog) = create_file_open_dialog() {
        unsafe {
            if dialog.Show(window).is_ok() {
                if let Ok(item) = dialog.GetResult() {
                    if let Ok(path_pwstr) = item.GetDisplayName(SIGDN_FILESYSPATH) {
                        let path = PathBuf::from(pwstr_to_string(PCWSTR(path_pwstr.0)));
                        CoTaskMemFree(Some(path_pwstr.0 as *const core::ffi::c_void));
                        match std::fs::read_to_string(&path) {
                            Ok(content) => {
                                if let Some(state) = get_app_state(window) {
                                    let wide_content: Vec<u16> = OsStr::new(&content).encode_wide().chain(Some(0)).collect();
                                    SetWindowTextW(state.edit_control, PCWSTR(wide_content.as_ptr())).ok();
                                    state.current_file = Some(path.clone());
                                    let title = format!("{} - Notepad Ultralight", path.file_name().unwrap().to_string_lossy());
                                    let wide_title: Vec<u16> = OsStr::new(&title).encode_wide().chain(Some(0)).collect();
                                    SetWindowTextW(window, PCWSTR(wide_title.as_ptr())).ok();
                                }
                            }
                            Err(e) => {
                                // Handle file read error
                            }
                        }
                    }
                }
            }
        }
    }
}

fn handle_save(window: HWND, save_as: bool) {
    let state = get_app_state(window).unwrap();
    let mut file_path = state.current_file.clone();

    if save_as || file_path.is_none() {
        if let Ok(dialog) = create_file_save_dialog() {
            unsafe {
                if dialog.Show(window).is_ok() {
                    if let Ok(item) = dialog.GetResult() {
                        if let Ok(path_pwstr) = item.GetDisplayName(SIGDN_FILESYSPATH) {
                            file_path = Some(PathBuf::from(pwstr_to_string(PCWSTR(path_pwstr.0))));
                            CoTaskMemFree(Some(path_pwstr.0 as *const core::ffi::c_void));
                        }
                    }
                }
            }
        }
    }

    if let Some(path) = file_path {
        let text_length = unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowTextLengthW(state.edit_control) } + 1;
        let mut buffer: Vec<u16> = vec![0; text_length as usize];
        let read_len = unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(state.edit_control, &mut buffer) };
        if read_len > 0 {
            let content = String::from_utf16_lossy(&buffer[..read_len as usize]);
            if std::fs::write(&path, content).is_ok() {
                state.current_file = Some(path.clone());
                let title = format!("{} - Notepad Ultralight", path.file_name().unwrap().to_string_lossy());
                let wide_title: Vec<u16> = OsStr::new(&title).encode_wide().chain(Some(0)).collect();
                unsafe { SetWindowTextW(window, PCWSTR(wide_title.as_ptr())).ok(); }
            } else {
                // Handle file write error
            }
        }
    }
}


fn create_file_open_dialog() -> windows::core::Result<IFileDialog> {
    let options = FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST;
    let dialog: IFileDialog = unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)? };
    unsafe {
        dialog.SetOptions(options)?;
    }
    Ok(dialog)
}

fn create_file_save_dialog() -> windows::core::Result<IFileDialog> {
    let options = FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_OVERWRITEPROMPT;
    let dialog: IFileDialog = unsafe { CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)? };
    unsafe {
        dialog.SetOptions(options)?;
    }
    Ok(dialog)
}

// Helper to convert PWSTR to a Rust String
fn pwstr_to_string(pwstr: PCWSTR) -> String {
    unsafe {
        let len = (0..).take_while(|&i| *pwstr.0.add(i) != 0).count();
        let slice = std::slice::from_raw_parts(pwstr.0, len);
        String::from_utf16_lossy(slice)
    }
}