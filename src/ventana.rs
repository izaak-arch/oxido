//! Lo que hay que saber y pedirle a Windows para gastar poca RAM. Lo usan Óxido, Cotorra y Recado.
#![cfg(windows)]
use std::{cell::RefCell, ffi::c_void, rc::Rc};
use tao::{platform::windows::WindowExtWindows, window::Window};
use webview2_com::{DownloadStartingEventHandler, Microsoft::Web::WebView2::Win32::*};
use windows_core::Interface;

/// Opciones del motor. Óxido, Cotorra y Recado comparten uno solo si son idénticas: al cambiarlas hay que publicar los tres.
/// Los valores por defecto de wry apagan SmartScreen; aquí se conservan los demás y no ese.
pub const ARGUMENTOS: &str = "--disable-features=msWebOOUI,msPdfOOUI --autoplay-policy=no-user-gesture-required --js-flags=--optimize-for-size";

type H = *mut c_void;
#[link(name = "user32")]
unsafe extern "system" {
    fn GetForegroundWindow() -> H;
    fn GetWindowRect(v: H, r: *mut [i32; 4]) -> i32;
    fn GetClassNameW(v: H, texto: *mut u16, largo: i32) -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> H;
    fn K32EmptyWorkingSet(h: H) -> i32;
}

#[allow(dead_code)] // solo la usa Óxido
pub fn al_frente(v: &Window) -> bool {
    unsafe { GetForegroundWindow() as isize == v.hwnd() as isize }
}

/// La ventana en uso cubre a esta por completo, como un juego a pantalla completa.
pub fn tapada(v: &Window) -> bool {
    unsafe {
        let otra = GetForegroundWindow();
        let (mut a, mut b, mut clase) = ([0; 4], [0; 4], [0u16; 16]);
        if otra.is_null() || otra as isize == v.hwnd() as isize || GetWindowRect(otra, &mut a) == 0 || GetWindowRect(v.hwnd() as _, &mut b) == 0 {
            return false;
        }
        // El escritorio ocupa toda la pantalla, pero está detrás.
        let n = GetClassNameW(otra, clase.as_mut_ptr(), 16).max(0) as usize;
        if ["Progman", "WorkerW"].contains(&String::from_utf16_lossy(&clase[..n]).as_str()) {
            return false;
        }
        // Una ventana maximizada sobresale unos píxeles de la pantalla.
        a[0] <= b[0] + 10 && a[1] <= b[1] + 10 && a[2] >= b[2] - 10 && a[3] >= b[3] - 10
    }
}

/// Saca de la RAM lo que este proceso no está usando. Sirve justo después de apagar el motor.
pub fn soltar() {
    unsafe { K32EmptyWorkingSet(GetCurrentProcess()) };
}

/// Descargas en marcha: apagar el motor las cortaría.
#[derive(Clone, Default)]
pub struct Descargas(Rc<RefCell<Vec<ICoreWebView2DownloadOperation>>>);

impl Descargas {
    /// wry marca cada descarga como "atendida" y eso esconde la ventana de WebView2, incluida la pregunta
    /// de conservar archivos poco comunes, sin la cual la descarga no termina. Este aviso corre después del
    /// de wry y la vuelve a mostrar.
    pub fn mostrar(&self, vista: &wry::WebView) -> windows_core::Result<()> {
        let w: ICoreWebView2_4 = wry::WebViewExtWindows::webview(vista).cast()?;
        let lista = self.0.clone();
        let aviso = DownloadStartingEventHandler::create(Box::new(move |_, args| {
            let Some(a) = args else { return Ok(()) };
            unsafe {
                if let Ok(d) = a.DownloadOperation() {
                    lista.borrow_mut().push(d);
                }
                a.SetHandled(false)
            }
        }));
        unsafe { w.add_DownloadStarting(&aviso, &mut Default::default()) }
    }

    pub fn en_marcha(&self) -> bool {
        let mut l = self.0.borrow_mut();
        l.retain(|d| {
            let mut e = Default::default();
            unsafe { d.State(&mut e) }.is_ok() && e == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS
        });
        !l.is_empty()
    }
}
