#![windows_subsystem = "windows"]

mod actualizar;
mod ajustes;
mod direccion;
mod extensiones;
mod historial;
#[cfg(windows)]
mod ventana;

use std::{borrow::Cow, fs, io, path::{Path, PathBuf}, rc::Rc, time::{Duration, Instant}};
use extensiones::Extensiones;
use ajustes::Ajustes;
use historial::Historial;
use tao::{
    dpi::{LogicalPosition, LogicalSize},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::{Fullscreen, Icon, ResizeDirection, Window, WindowBuilder},
};
use wry::{NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder, http::Response};

const ALTO_BARRA: f64 = 88.0;
const INICIO: &str = "oxido://localhost/inicio";
const EXTENSIONES: &str = "oxido://localhost/extensiones";
const AJUSTES: &str = "oxido://localhost/ajustes";
const APAGAR: Duration = Duration::from_secs(if cfg!(debug_assertions) { 8 } else { 300 });
/// Con la ventana cerrada en segundo plano ya no se va a volver enseguida.
const APAGAR_CERRADA: Duration = Duration::from_secs(if cfg!(debug_assertions) { 4 } else { 60 });
/// Sin uso por este rato, el motor suelta la memoria que tenía guardada.
#[cfg(windows)]
const SOLTAR: Duration = Duration::from_secs(60);
const BUSCAR_VERSION: Duration = Duration::from_secs(600);
const SONDEO: Duration = Duration::from_millis(250);

enum Ev {
    /// Orden de la barra (de confianza): "comando argumento".
    Barra(String),
    /// Atajo de teclado llegado desde una página (no confiable): solo órdenes sin argumento.
    Atajo(u32, String),
    /// Respuesta de `ocupada.js`: si apagar esta pestaña haría perder algo.
    Ocupada(u32, bool),
    /// Orden de la página de extensiones, comprobada por su dirección de origen.
    Extension(String),
    ExtensionLista(io::Result<Option<extensiones::Lista>>),
    /// Respuesta del motor para la página de extensiones, y si hay que volver a pedir la lista.
    ExtensionAviso(serde_json::Value, bool),
    /// Orden de la pantalla inicial, comprobada por su dirección de origen.
    Inicio(u32, String),
    /// Búsquedas parecidas para la consulta número tanto, de una pestaña de inicio o de la barra (`None`).
    Similares(Option<u32>, u32, Vec<String>),
    Titulo(u32, String),
    Carga(u32, bool),
    Abrir(String),
    VersionNueva(String),
    InstaladorListo(io::Result<PathBuf>),
    /// Volver a la ventana o salir del todo, pedido desde el icono junto al reloj.
    #[cfg(windows)]
    Mostrar,
    #[cfg(windows)]
    Salir,
    /// Opción elegida en el menú de una pestaña: la misma orden que mandaría la barra.
    #[cfg(windows)]
    Menu(String),
    /// Pulso periódico para notar cambios que nadie avisa (historial, enlaces de otras apps).
    Pulso,
}

struct Pestana {
    id: u32,
    /// `None` si su motor está apagado: recuperada y todavía sin mirar, o mucho rato sin uso. Se crea al activarla.
    vista: Option<WebView>,
    titulo: String,
    url: String,
    /// Última dirección anotada en el historial.
    anotada: String,
    cargando: bool,
    /// Se le pidió al motor gastar menos memoria.
    #[cfg(windows)]
    ahorrando: bool,
    /// Se le está preguntando a la página si se puede apagar.
    preguntada: bool,
    /// Última vez que se vio.
    vista_el: Instant,
}

#[cfg(windows)]
impl Pestana {
    fn ahorrar(&mut self, si: bool) {
        if self.ahorrando != si
            && let Some(v) = &self.vista
        {
            motor::memoria(v, si);
            self.ahorrando = si;
        }
    }
}

struct Navegador {
    ventana: Window,
    contexto: WebContext,
    proxy: EventLoopProxy<Ev>,
    /// `None` con la ventana escondida y todo apagado: así se cierra el motor completo.
    barra: Option<WebView>,
    /// Intentos seguidos de volver a encender el motor.
    fallos: u32,
    #[cfg(windows)]
    descargas: ventana::Descargas,
    pestanas: Vec<Pestana>,
    activa: u32,
    siguiente_id: u32,
    cerradas: Vec<String>,
    completa: bool,
    version_nueva: Option<String>,
    actualizando: bool,
    extensiones: Rc<Extensiones>,
    por_aceptar: Option<extensiones::Lista>,
    /// Id elegido en la tienda; se descarga cuando la página de extensiones ya puede mostrar el resultado.
    de_tienda: Option<String>,
    historial: Historial,
    ajustes: Ajustes,
    /// Lo último escrito en `sesion.json`.
    sesion: String,
    guardado: Instant,
    /// Alto que ocupa la lista de sugerencias bajo la barra.
    alto_lista: f64,
    ultimo_estado: String,
    #[cfg(windows)]
    bandeja: Option<tray_icon::TrayIcon>,
    #[cfg(target_os = "linux")]
    caja: gtk::Fixed,
}

/// Lo común a todas las vistas: páginas internas y opciones del motor, que deben ser idénticas entre ellas.
fn con_paginas(b: WebViewBuilder<'_>, primera: bool) -> WebViewBuilder<'_> {
    #[cfg(windows)]
    let b = {
        use wry::WebViewBuilderExtWindows;
        b.with_browser_extensions_enabled(true).with_additional_browser_args(ventana::ARGUMENTOS)
    };
    // En Linux el protocolo se registra una sola vez por contexto; en Windows, una por vista.
    if !primera && cfg!(target_os = "linux") {
        return b;
    }
    b.with_custom_protocol("oxido".into(), |_, pedido| {
        let html = match pedido.uri().path() {
            "/barra" => include_str!("barra.html"),
            "/extensiones" => include_str!("extensiones.html"),
            "/ajustes" => include_str!("ajustes.html"),
            _ => include_str!("inicio.html"),
        };
        Response::builder()
            .header("Content-Type", "text/html; charset=utf-8")
            // Que ninguna página las ponga dentro de la suya para engañar con los clics.
            .header("Content-Security-Policy", "frame-ancestors 'none'")
            .body(Cow::Borrowed(html.as_bytes()))
            .unwrap()
    })
}

/// Lo único que una página puede pedir. El resto de las órdenes son de la barra.
fn es_atajo(o: &str) -> bool {
    ["nueva", "cerrar", "direccion", "recargar", "descargas", "favorito", "siguiente", "anterior", "reabrir"].contains(&o)
        || o.strip_prefix("pestana").is_some_and(|n| n.len() == 1)
}

fn es_inicio(url: &str) -> bool {
    ["oxido://localhost/", "http://oxido.localhost/", "https://oxido.localhost/"].iter().any(|p| url.starts_with(p))
}

/// Hace que las vistas se respeten al superponerse y, si se pide, pone esta encima de las demás.
#[cfg(windows)]
fn apilar(vista: &WebView, encima: bool) {
    use std::ffi::c_void;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetWindowLongPtrW(v: *mut c_void, i: i32) -> isize;
        fn SetWindowLongPtrW(v: *mut c_void, i: i32, x: isize) -> isize;
        fn SetWindowPos(v: *mut c_void, tras: *mut c_void, x: i32, y: i32, an: i32, al: i32, modo: u32) -> i32;
    }
    let mut v = Default::default();
    unsafe {
        if wry::WebViewExtWindows::controller(vista).ParentWindow(&mut v).is_ok() {
            // GWL_STYLE con WS_CLIPSIBLINGS; después HWND_TOP sin mover, cambiar de tamaño ni activar.
            SetWindowLongPtrW(v.0, -16, GetWindowLongPtrW(v.0, -16) | 0x0400_0000);
            if encima {
                SetWindowPos(v.0, std::ptr::null_mut(), 0, 0, 0, 0, 0x13);
            }
        }
    }
}
fn es_extensiones(url: &str) -> bool {
    es_inicio(url) && url.ends_with("/extensiones")
}

fn marco(ventana: &Window, y: f64, alto: Option<f64>) -> Rect {
    let t = ventana.inner_size().to_logical::<f64>(ventana.scale_factor());
    Rect {
        position: LogicalPosition::new(0.0, y).into(),
        size: LogicalSize::new(t.width, alto.unwrap_or((t.height - y).max(1.0))).into(),
    }
}

impl Navegador {
    fn actual(&self) -> Option<&Pestana> {
        self.pestanas.iter().find(|p| p.id == self.activa)
    }

    fn nueva(&mut self, url: Option<&str>) -> wry::Result<()> {
        let id = self.agregar(url.unwrap_or(INICIO), String::new(), false)?;
        self.activar(id);
        if url.is_none() {
            self.enfocar_direccion();
        }
        Ok(())
    }

    fn agregar(&mut self, url: &str, titulo: String, pendiente: bool) -> wry::Result<u32> {
        let id = self.siguiente_id;
        self.siguiente_id += 1;
        let vista = if pendiente { None } else { Some(self.crear_vista(id, url)?) };
        self.pestanas.push(Pestana {
            id,
            vista,
            titulo,
            url: url.into(),
            anotada: String::new(),
            cargando: !pendiente,
            #[cfg(windows)]
            ahorrando: false,
            preguntada: false,
            vista_el: Instant::now(),
        });
        Ok(id)
    }

    fn crear_vista(&mut self, id: u32, url: &str) -> wry::Result<WebView> {
        let p = &self.proxy;
        let (p1, p2, p3, p4) = (p.clone(), p.clone(), p.clone(), p.clone());
        let b = con_paginas(WebViewBuilder::new_with_web_context(&mut self.contexto), false)
            .with_bounds(marco(&self.ventana, ALTO_BARRA, None))
            .with_background_color((255, 255, 255, 255)) // las páginas sin fondo propio esperan blanco
            .with_devtools(true)
            .with_hotkeys_zoom(true)
            .with_clipboard(true)
            .with_initialization_script_for_main_only(include_str!("ocupada.js"), true)
            .with_initialization_script_for_main_only(include_str!("atajos.js"), true)
            .with_ipc_handler(move |m| {
                // La dirección la informa el motor junto con el mensaje: una página no la puede fingir.
                let interna = es_inicio(&m.uri().to_string());
                let texto = m.into_body();
                let _ = p1.send_event(match texto.split_once(' ') {
                    Some(("ext", o)) if interna => Ev::Extension(o.into()),
                    Some(("inicio", o)) if interna => Ev::Inicio(id, o.into()),
                    _ => Ev::Atajo(id, texto),
                });
            })
            .with_document_title_changed_handler(move |t| {
                let _ = p2.send_event(Ev::Titulo(id, t));
            })
            .with_on_page_load_handler(move |e, _| {
                let _ = p3.send_event(Ev::Carga(id, matches!(e, PageLoadEvent::Started)));
            })
            .with_new_window_req_handler(move |url, f| {
                // Con tamaño pedido es un popup real (p. ej. iniciar sesión) y necesita a su página madre.
                if f.size.is_some() {
                    return NewWindowResponse::Allow;
                }
                let _ = p4.send_event(Ev::Abrir(url));
                NewWindowResponse::Deny
            })
            .with_url(url);
        #[cfg(target_os = "linux")]
        let vista = wry::WebViewBuilderExtUnix::build_gtk(b, &self.caja)?;
        #[cfg(not(target_os = "linux"))]
        let vista = b.build_as_child(&self.ventana)?;
        #[cfg(windows)]
        if let Err(e) = self.descargas.mostrar(&vista) {
            avisar_error(&format!("Esta pestaña no podrá mostrar las descargas: {e}"));
        }
        #[cfg(windows)]
        {
            apilar(&vista, false);
            motor::avisos(&vista, !self.ajustes.sin_avisos);
            motor::atajos(&vista, id, self.proxy.clone());
        }
        Ok(vista)
    }

    fn activar(&mut self, id: u32) {
        if let Some(p) = self.pestanas.iter_mut().find(|p| p.id == self.activa) {
            p.vista_el = Instant::now();
        }
        let Some(i) = self.pestanas.iter().position(|p| p.id == id) else { return };
        if let Err(e) = self.encender(i) {
            return avisar_error(&format!("No se pudo abrir la pestaña: {e}"));
        }
        let marco = self.marco_pagina();
        let nueva = &mut self.pestanas[i];
        nueva.vista_el = Instant::now();
        #[cfg(windows)]
        nueva.ahorrar(false);
        if let Some(v) = &nueva.vista {
            let _ = v.set_bounds(marco);
            let _ = v.set_visible(true);
            let _ = v.focus();
        }
        for v in self.pestanas.iter().filter(|p| p.id != id).filter_map(|p| p.vista.as_ref()) {
            let _ = v.set_visible(false);
        }
        self.activa = id;
    }

    /// Crea el motor de una pestaña si lo tenía apagado.
    fn encender(&mut self, i: usize) -> wry::Result<()> {
        if self.pestanas[i].vista.is_none() {
            let v = self.crear_vista(self.pestanas[i].id, &self.pestanas[i].url.clone())?;
            self.pestanas[i].vista = Some(v);
            self.pestanas[i].cargando = true;
        }
        Ok(())
    }

    /// Devuelve `true` si ya no quedan pestañas.
    fn cerrar(&mut self, id: u32) -> bool {
        let Some(i) = self.pestanas.iter().position(|p| p.id == id) else { return false };
        let p = self.pestanas.remove(i);
        if !es_inicio(&p.url) {
            self.cerradas.push(p.url);
        }
        if self.activa == id && !self.pestanas.is_empty() {
            self.activar(self.pestanas[i.min(self.pestanas.len() - 1)].id);
        }
        self.pestanas.is_empty()
    }

    fn mover(&mut self, paso: isize) {
        if let Some(i) = self.pestanas.iter().position(|p| p.id == self.activa) {
            let n = self.pestanas.len() as isize;
            self.activar(self.pestanas[(i as isize + paso).rem_euclid(n) as usize].id);
        }
    }

    /// Esconde la ventana sin cerrar las pestañas, para que siga lo que esté sonando.
    /// Devuelve `true` si hay que salir de verdad: sin icono junto al reloj no habría cómo cerrarlo después.
    fn esconder(&mut self) -> bool {
        if !self.ajustes.fondo {
            return true;
        }
        #[cfg(windows)]
        if self.bandeja.is_none() {
            return true;
        }
        self.ventana.set_visible(false);
        // Como una pestaña de fondo: el sonido sigue, pero no se gasta en dibujar la página.
        if let Some(p) = self.pestanas.iter_mut().find(|p| p.id == self.activa) {
            let _ = p.vista.as_ref().map(|v| v.set_visible(false));
            p.vista_el = Instant::now();
        }
        false
    }

    /// Minimizada o cerrada en segundo plano.
    fn escondida(&self) -> bool {
        !self.ventana.is_visible() || self.ventana.is_minimized()
    }

    fn se_ve(&self, id: u32) -> bool {
        #[cfg(windows)]
        let tapada = ventana::tapada(&self.ventana);
        #[cfg(not(windows))]
        let tapada = false;
        id == self.activa && !self.escondida() && !tapada
    }

    fn sin_uso(&self, p: &Pestana) -> bool {
        p.vista_el.elapsed() > if self.ventana.is_visible() { APAGAR } else { APAGAR_CERRADA } && !self.se_ve(p.id)
    }

    /// Baja la memoria de lo que no se usa y apaga el motor de las pestañas que llevan más rato sin verse.
    fn ahorrar(&mut self) {
        #[cfg(windows)]
        {
            if let Some(b) = &self.barra {
                motor::memoria(b, self.escondida());
            }
            for p in &mut self.pestanas {
                // Sonar cuenta como uso: ni un video ni una llamada se tocan.
                if p.vista.as_ref().is_some_and(motor::suena) {
                    p.vista_el = Instant::now();
                }
                if p.vista_el.elapsed() > SOLTAR {
                    p.ahorrar(true);
                }
            }
            if self.descargas.en_marcha() {
                return;
            }
        }
        if !self.ajustes.dormir {
            return;
        }
        for i in 0..self.pestanas.len() {
            let p = &self.pestanas[i];
            let Some(v) = p.vista.as_ref().filter(|_| !p.preguntada && self.sin_uso(p)) else { continue };
            let (id, proxy) = (p.id, self.proxy.clone());
            let r = v.evaluate_script_with_callback("window.__ocupada?.(true)", move |r| drop(proxy.send_event(Ev::Ocupada(id, r == "true"))));
            self.pestanas[i].preguntada = r.is_ok();
        }
        // Sin nada encendido, cerrar también la barra termina el motor entero.
        if self.barra.is_some() && self.escondida() && !self.pestanas.is_empty() && self.pestanas.iter().all(|p| p.vista.is_none()) {
            self.barra = None;
            #[cfg(windows)]
            ventana::soltar();
        }
    }

    fn apagar(&mut self, id: u32, ocupada: bool) {
        let Some(i) = self.pestanas.iter().position(|p| p.id == id) else { return };
        let sin_uso = self.sin_uso(&self.pestanas[i]);
        let p = &mut self.pestanas[i];
        p.preguntada = false;
        if ocupada {
            p.vista_el = Instant::now(); // se le vuelve a preguntar más adelante
        } else if sin_uso && let Some(v) = p.vista.take() {
            if let Ok(u) = v.url()
                && !u.is_empty()
            {
                p.url = u;
            }
            p.cargando = false;
            #[cfg(windows)]
            {
                p.ahorrando = false;
            }
        }
    }

    /// Vuelve a encender lo que se apagó y mantiene despierta la pestaña que se está mirando.
    fn despertar(&mut self) {
        if self.escondida() || self.fallos >= 20 {
            return;
        }
        let Some(i) = self.pestanas.iter().position(|p| p.id == self.activa) else { return };
        let apagada = self.pestanas[i].vista.is_none();
        if self.barra.is_none() || (apagada && self.se_ve(self.activa)) {
            // El motor anterior puede estar terminando de cerrarse: se insiste unos segundos antes de avisar.
            if let Err(e) = self.encender_todo(i) {
                self.fallos += 1;
                if self.fallos == 20 {
                    avisar_error(&format!("No se pudo volver a abrir la página. Cierra Óxido desde su icono junto al reloj y ábrelo de nuevo.\n\nDetalle: {e}"));
                }
                return;
            }
            self.fallos = 0;
            self.activar(self.activa);
        }
        #[cfg(windows)]
        if ventana::al_frente(&self.ventana) {
            self.pestanas[i].vista_el = Instant::now();
            self.pestanas[i].ahorrar(false);
        }
        #[cfg(not(windows))]
        if self.se_ve(self.activa) {
            self.pestanas[i].vista_el = Instant::now();
        }
    }

    fn encender_todo(&mut self, i: usize) -> wry::Result<()> {
        if self.barra.is_none() {
            self.alto_lista = 0.0;
            let b = armar_barra(&mut self.contexto, &self.ventana, &self.proxy, false);
            #[cfg(target_os = "linux")]
            let b = wry::WebViewBuilderExtUnix::build_gtk(b, &self.caja)?;
            #[cfg(not(target_os = "linux"))]
            let b = b.build_as_child(&self.ventana)?;
            #[cfg(windows)]
            motor::avisos(&b, !self.ajustes.sin_avisos);
            self.barra = Some(b);
            self.ultimo_estado.clear();
        }
        self.encender(i)
    }

    /// Deja escritas las pestañas abiertas para la próxima vez. Al actualizar se guardan siempre.
    fn guardar_sesion(&mut self) {
        let mut v = serde_json::json!({"activa": 0, "pestanas": []});
        if self.ajustes.recuperar || self.actualizando {
            for p in &self.pestanas {
                let url = p.vista.as_ref().map_or_else(|| p.url.clone(), |v| v.url().unwrap_or_default());
                if url.is_empty() || url == "about:blank" || es_inicio(&url) || url.starts_with("chrome-extension:") {
                    continue;
                }
                let l = v["pestanas"].as_array_mut().unwrap();
                l.push(serde_json::json!({"u": url, "t": p.titulo}));
                if p.id == self.activa {
                    v["activa"] = (l.len() - 1).into();
                }
            }
        }
        let texto = v.to_string();
        if texto != self.sesion {
            let (ruta, tmp) = (carpeta_datos().join("sesion.json"), carpeta_datos().join("sesion.tmp"));
            match fs::write(&tmp, &texto).and_then(|_| fs::rename(tmp, ruta)) {
                Ok(()) => self.sesion = texto,
                Err(e) => eprintln!("no se pudieron guardar las pestañas: {e}"),
            }
        }
    }

    fn recuperar_sesion(&mut self, activar: bool) -> wry::Result<()> {
        let v: serde_json::Value = fs::read(carpeta_datos().join("sesion.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let mut ids = vec![];
        for p in v["pestanas"].as_array().into_iter().flatten() {
            if let Some(u) = p["u"].as_str() {
                ids.push(self.agregar(u, p["t"].as_str().unwrap_or_default().into(), true)?);
            }
        }
        if activar && !ids.is_empty() {
            self.activar(ids[(v["activa"].as_u64().unwrap_or(0) as usize).min(ids.len() - 1)]);
        }
        Ok(())
    }

    /// Menú del clic derecho sobre una pestaña.
    #[cfg(windows)]
    fn menu(&self, id: u32) {
        use tao::platform::windows::WindowExtWindows;
        use tray_icon::menu::{ContextMenu, Menu, MenuItem};
        let Some(p) = self.pestanas.iter().find(|p| p.id == id) else { return };
        let voz = if p.vista.as_ref().is_some_and(motor::muda) { "Activar sonido" } else { "Silenciar" };
        let menu = Menu::new();
        for (orden, texto) in [("recargar", "Recargar"), ("duplicar", "Duplicar"), ("silenciar", voz), ("otras", "Cerrar las demás"), ("cerrar", "Cerrar")] {
            let _ = menu.append(&MenuItem::with_id(format!("{orden} {id}"), texto, orden != "otras" || self.pestanas.len() > 1, None));
        }
        unsafe { menu.show_context_menu_for_hwnd(self.ventana.hwnd(), None) };
    }

    fn mostrar(&mut self) {
        self.ventana.set_minimized(false);
        if !self.ventana.is_visible() {
            self.ventana.set_visible(true);
            self.fallos = 0;
            self.despertar();
            // Si sonaba en segundo plano nunca se apagó, pero estaba sin dibujar.
            if self.barra.is_some() {
                self.activar(self.activa);
            }
        }
        self.ventana.set_focus();
    }

    /// Abre los enlaces que dejaron otras aplicaciones (ver `ser_unico`) y trae la ventana al frente.
    fn recibir_enlaces(&mut self) -> wry::Result<()> {
        let Ok(archivos) = fs::read_dir(carpeta_datos().join("enlaces")) else { return Ok(()) };
        let mut rutas: Vec<_> = archivos.flatten().map(|a| a.path()).collect();
        rutas.sort();
        for ruta in rutas {
            let Ok(url) = fs::read_to_string(&ruta) else { continue };
            // Si no se pudo borrar se deja para después: abrirlo ahora lo repetiría en cada vuelta.
            if fs::remove_file(&ruta).is_err() {
                continue;
            }
            self.mostrar();
            if !url.is_empty() {
                self.nueva(Some(&direccion::resolver(&url)))?;
            }
        }
        if self.pestanas.is_empty() {
            self.nueva(None)?;
        }
        Ok(())
    }

    fn descargar_version(&mut self) {
        let Some(version) = self.version_nueva.clone().filter(|_| !self.actualizando) else { return };
        self.actualizando = true;
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let carpeta = carpeta_datos().join("actualizacion");
            let destino = carpeta.join("Instalar Oxido.exe");
            let listo = fs::create_dir_all(&carpeta)
                .and_then(|_| actualizar::descargar(&version, &destino))
                .map(|_| destino);
            let _ = proxy.send_event(Ev::InstaladorListo(listo));
        });
    }

    /// Lanza el instalador, que espera a que Óxido se cierre y lo vuelve a abrir con las mismas pestañas.
    fn instalar(&self, instalador: &Path) -> io::Result<()> {
        std::process::Command::new(instalador).args(["/S", "/REABRIR"]).spawn()?;
        Ok(())
    }

    /// Anota en el historial la página de una pestaña, si cambió, o su título nuevo.
    fn anotar(&mut self, id: u32) {
        let Some(p) = self.pestanas.iter_mut().find(|p| p.id == id) else { return };
        let Some(Ok(url)) = p.vista.as_ref().map(|v| v.url()) else { return };
        let nueva = p.anotada != url;
        self.historial.visitar(&url, &p.titulo, nueva);
        p.anotada = url;
    }

    fn guardar_historial(&mut self) {
        self.guardado = Instant::now();
        self.guardar_sesion();
        #[cfg(windows)]
        for v in self.pestanas.iter().filter_map(|p| p.vista.as_ref()) {
            self.historial.poner_icono(&v.url().unwrap_or_default(), &motor::icono(v));
        }
        // Perder el historial no debe interrumpir la navegación.
        if let Err(e) = self.historial.guardar() {
            eprintln!("no se pudo guardar el historial: {e}");
        }
    }

    /// Órdenes de la pantalla inicial.
    fn inicio(&mut self, id: u32, texto: &str) -> wry::Result<()> {
        let (cmd, arg) = texto.split_once(' ').unwrap_or((texto, ""));
        match cmd {
            "datos" => {}
            "sugerir" | "similares-a" => {
                let (n, t) = arg.split_once(' ').unwrap_or((arg, ""));
                let n: u32 = n.parse().unwrap_or(0);
                if cmd == "similares-a" {
                    self.pedir_similares(Some(id), n, t);
                } else if let Some(v) = self.en_inicio(id) {
                    v.evaluate_script(&format!("sugerencias({n}, {})", serde_json::Value::from(self.historial.sugerir(t))))?;
                }
                return Ok(());
            }
            "ir" | "buscar" => {
                if let Some(v) = self.pestanas.iter().find(|p| p.id == id).and_then(|p| p.vista.as_ref()) {
                    v.load_url(&if cmd == "ir" { direccion::resolver(arg) } else { direccion::buscar(arg) })?;
                }
                return Ok(());
            }
            "olvidar" => self.olvidar(arg),
            "borrar" => self.historial.borrar(),
            "similares" => self.historial.poner_similares(arg == "si"),
            "ajuste" => {
                let (nombre, valor) = arg.split_once(' ').unwrap_or((arg, ""));
                if let Err(e) = self.ajustes.poner(nombre, valor == "si") {
                    avisar_error(&format!("No se pudo guardar el ajuste: {e}"));
                }
                #[cfg(windows)]
                if nombre == "sin_avisos" {
                    // SmartScreen solo se apaga si todas las vistas están de acuerdo.
                    for v in self.pestanas.iter().filter_map(|p| p.vista.as_ref()).chain(&self.barra) {
                        motor::avisos(v, !self.ajustes.sin_avisos);
                    }
                }
            }
            _ => return Ok(()),
        }
        // Solo a la propia página: si ya navegó a otra, el historial no sale de aquí.
        if let Some(vista) = self.en_inicio(id) {
            let mut v = self.historial.resumen();
            v["ajustes"] = self.ajustes.json();
            vista.evaluate_script(&format!("window.recibir && recibir({v})"))?;
        }
        Ok(())
    }

    fn en_inicio(&self, id: u32) -> Option<&WebView> {
        self.pestanas.iter().find(|p| p.id == id)?.vista.as_ref().filter(|v| v.url().is_ok_and(|u| es_inicio(&u)))
    }

    fn pedir_similares(&self, de: Option<u32>, n: u32, texto: &str) {
        if self.historial.similares {
            let (t, proxy) = (texto.to_string(), self.proxy.clone());
            std::thread::spawn(move || proxy.send_event(Ev::Similares(de, n, actualizar::similares(&t))).is_ok());
        }
    }

    /// "b texto" para una búsqueda o "p dirección" para una página.
    fn olvidar(&mut self, arg: &str) {
        if let Some((tipo, que)) = arg.split_once(' ') {
            self.historial.olvidar(tipo == "b", que);
        }
    }

    fn avisar_extensiones(&self, v: &serde_json::Value) {
        for vista in self.pestanas.iter().filter_map(|p| p.vista.as_ref()).filter(|v| v.url().is_ok_and(|u| es_extensiones(&u))) {
            let _ = vista.evaluate_script(&format!("window.recibir && recibir({v})"));
        }
    }

    fn listar_extensiones(&self) {
        let (ext, proxy) = (self.extensiones.clone(), self.proxy.clone());
        let Some(barra) = &self.barra else { return };
        let r = extensiones::motor::listar(barra, move |l| {
            let v = match l {
                Ok(l) => serde_json::json!({"lista": ext.fichas(&l)}),
                Err(e) => serde_json::json!({"lista": [], "error": format!("No se pudo leer la lista: {e}")}),
            };
            let _ = proxy.send_event(Ev::ExtensionAviso(v, false));
        });
        if let Err(e) = r {
            self.avisar_extensiones(&serde_json::json!({"lista": [], "error": format!("Este PC necesita una versión más nueva de WebView2 para usar extensiones. Detalle: {e}")}));
        }
    }

    /// Órdenes de la página de extensiones: "comando id".
    fn extension(&mut self, texto: &str) -> wry::Result<()> {
        let (cmd, id) = texto.split_once(' ').unwrap_or((texto, ""));
        let (ext, proxy) = (self.extensiones.clone(), self.proxy.clone());
        let responder = move |hecho: &str, r: Result<(), String>| {
            let v = match r {
                Ok(()) => serde_json::json!({"hecho": hecho}),
                Err(e) => serde_json::json!({"error": format!("No funcionó. Detalle: {e}")}),
            };
            let _ = proxy.send_event(Ev::ExtensionAviso(v, true));
        };
        let Some(barra) = &self.barra else { return Ok(()) };
        let r = match cmd {
            "lista" => {
                self.listar_extensiones();
                if let Some(id) = self.de_tienda.take() {
                    self.avisar_extensiones(&serde_json::json!({"espera": "Descargando la extensión desde la Chrome Web Store…"}));
                    let (base, proxy) = (self.extensiones.base().to_path_buf(), self.proxy.clone());
                    std::thread::spawn(move || {
                        let _ = proxy.send_event(Ev::ExtensionLista(Extensiones::con_base(base).de_tienda(&id).map(Some)));
                    });
                }
                return Ok(());
            }
            "carpeta" | "archivo" => {
                let (archivo, base, proxy) = (cmd == "archivo", self.extensiones.base().to_path_buf(), self.proxy.clone());
                // En otro hilo, para que la ventana de Windows y la copia no congelen el navegador.
                std::thread::spawn(move || {
                    let r = extensiones::elegir(archivo).map(|o| Extensiones::con_base(base).preparar(&o)).transpose();
                    let _ = proxy.send_event(Ev::ExtensionLista(r));
                });
                return Ok(());
            }
            "cancelar" => {
                if let Some(l) = self.por_aceptar.take() {
                    ext.descartar(l);
                }
                return Ok(());
            }
            "confirmar" => {
                let Some(l) = self.por_aceptar.take() else { return Ok(()) };
                let carpeta = l.carpeta.clone();
                extensiones::motor::agregar(barra, &carpeta, move |r| {
                    let r = r.map_err(|e| e.to_string()).and_then(|id| ext.anotar(&id, &l.carpeta).map_err(|e| e.to_string()));
                    if r.is_err() {
                        ext.descartar(l);
                    }
                    responder("Extensión agregada. Recarga las páginas abiertas para que empiece a funcionar.", r);
                })
            }
            "activar" | "desactivar" => {
                let si = cmd == "activar";
                extensiones::motor::cambiar(barra, id.into(), Some(si), move |r| {
                    responder(if si { "Extensión activada" } else { "Extensión desactivada" }, r.map_err(|e| e.to_string()))
                })
            }
            "quitar" => {
                let id = id.to_string();
                extensiones::motor::cambiar(barra, id.clone(), None, move |r| {
                    responder("Extensión quitada", r.map_err(|e| e.to_string()).and_then(|_| ext.olvidar(&id).map_err(|e| e.to_string())))
                })
            }
            "abrir" | "opciones" => {
                if let Some(u) = ext.direccion(id, cmd == "abrir") {
                    self.nueva(Some(&u))?;
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        if let Err(e) = r {
            self.avisar_extensiones(&serde_json::json!({"error": format!("No funcionó. Detalle: {e}")}));
        }
        Ok(())
    }

    fn en_barra(&self, js: &str) {
        let _ = self.barra.as_ref().map(|b| b.evaluate_script(js));
    }

    fn enfocar_direccion(&self) {
        if let Some(b) = &self.barra {
            let _ = b.focus();
            let _ = b.evaluate_script("enfocar()");
        }
    }

    /// Ejecuta una orden. Devuelve `true` si hay que salir.
    fn orden(&mut self, texto: &str) -> wry::Result<bool> {
        let (cmd, arg) = texto.split_once(' ').unwrap_or((texto, ""));
        let id = arg.parse().unwrap_or(self.activa);
        match cmd {
            "nueva" => self.nueva(None)?,
            "cerrar" => return Ok(self.cerrar(id)),
            "activar" => self.activar(id),
            "siguiente" => self.mover(1),
            "anterior" => self.mover(-1),
            "direccion" => self.enfocar_direccion(),
            "reabrir" => {
                if let Some(url) = self.cerradas.pop() {
                    self.nueva(Some(&url))?;
                }
            }
            "lista" => self.ultimo_estado.clear(),
            "favorito" => self.en_barra("$('fav').click()"),
            "ajustes" => match self.pestanas.iter().find(|p| es_inicio(&p.url) && p.url.ends_with("/ajustes")).map(|p| p.id) {
                Some(id) => self.activar(id),
                None => self.nueva(Some(AJUSTES))?,
            },
            // "id lugar": la pestaña arrastrada queda en ese lugar.
            "colocar" => {
                let mut n = arg.split(' ').map(|n| n.parse::<usize>().ok());
                if let (Some(Some(id)), Some(Some(a))) = (n.next(), n.next())
                    && let Some(de) = self.pestanas.iter().position(|p| p.id as usize == id)
                {
                    let p = self.pestanas.remove(de);
                    self.pestanas.insert(a.min(self.pestanas.len()), p);
                }
            }
            "duplicar" => {
                if let Some(url) = self.pestanas.iter().find(|p| p.id == id).map(|p| p.url.clone()) {
                    self.nueva(Some(&url))?;
                }
            }
            "otras" => {
                self.activar(id);
                for otra in self.pestanas.iter().map(|p| p.id).filter(|x| *x != id).collect::<Vec<_>>() {
                    self.cerrar(otra);
                }
            }
            #[cfg(windows)]
            "silenciar" => {
                if let Some(v) = self.pestanas.iter().find(|p| p.id == id).and_then(|p| p.vista.as_ref()) {
                    motor::silenciar(v, !motor::muda(v));
                }
            }
            #[cfg(windows)]
            "menu" => self.menu(id),
            _ if cmd.strip_prefix("pestana").is_some_and(|n| n.parse::<usize>().is_ok()) => {
                let n: usize = cmd["pestana".len()..].parse().unwrap_or(1);
                // Como en los demás navegadores, el 9 es siempre la última.
                let p = if n == 9 { self.pestanas.last() } else { self.pestanas.get(n.wrapping_sub(1)) };
                if let Some(id) = p.map(|p| p.id) {
                    self.activar(id);
                }
            }
            "recargar" => {
                if let Some(v) = self.pestanas.iter().find(|p| p.id == id).and_then(|p| p.vista.as_ref()) {
                    v.reload()?;
                }
            }
            "extensiones" => match self.pestanas.iter().find(|p| es_extensiones(&p.url)).map(|p| p.id) {
                Some(id) => self.activar(id),
                None => self.nueva(Some(EXTENSIONES))?,
            },
            // "número texto": el número deja descartar respuestas que llegan tarde.
            "sugerir" | "similares" => {
                let (n, t) = arg.split_once(' ').unwrap_or((arg, ""));
                let n: u32 = n.parse().unwrap_or(0);
                if cmd == "sugerir" {
                    self.en_barra(&format!("sugerencias({n}, {})", serde_json::Value::from(self.historial.sugerir(t))));
                } else {
                    self.pedir_similares(None, n, t);
                }
            }
            "olvidar" => self.olvidar(arg),
            "altura" => {
                let antes = self.alto_lista;
                self.alto_lista = arg.parse::<f64>().ok().filter(|a| a.is_finite()).unwrap_or(0.0).clamp(0.0, 600.0);
                if self.alto_lista != antes {
                    self.acomodar();
                }
                #[cfg(windows)]
                if self.alto_lista > 0.0
                    && antes == 0.0
                    && let Some(b) = &self.barra
                {
                    apilar(b, true);
                }
            }
            "tienda" => {
                let Some(ext) = self.actual().and_then(|p| direccion::extension_de_tienda(&p.url)).map(String::from) else { return Ok(false) };
                self.de_tienda = Some(ext);
                let abierta = self.pestanas.iter().any(|p| es_extensiones(&p.url));
                self.orden("extensiones")?;
                // Si la pestaña es nueva, la propia página pide la lista al cargar.
                if abierta {
                    self.extension("lista")?;
                }
            }
            _ => {
                let Some(v) = self.actual().and_then(|p| p.vista.as_ref()) else { return Ok(false) };
                match cmd {
                    "ir" | "buscar" if !arg.trim().is_empty() => {
                        v.load_url(&if cmd == "ir" { direccion::resolver(arg) } else { direccion::buscar(arg) })?;
                        v.focus()?;
                    }
                    "atras" => v.go_back()?,
                    "adelante" => v.go_forward()?,
                    #[cfg(windows)]
                    "descargas" => {
                        use {webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_9, windows_core::Interface};
                        let w = wry::WebViewExtWindows::webview(v);
                        if let Err(e) = w.cast::<ICoreWebView2_9>().and_then(|w| unsafe { w.OpenDefaultDownloadDialog() }) {
                            avisar_error(&format!("No se pudo abrir la lista de descargas: {e}"));
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(false)
    }

    /// Lee el estado real de la pestaña activa y repinta la barra solo si algo cambió.
    fn sincronizar(&mut self) {
        let Some(p) = self.pestanas.iter_mut().find(|p| p.id == self.activa) else { return };
        let Some(v) = &p.vista else { return };
        if let Ok(u) = v.url()
            && !u.is_empty()
        {
            p.url = u;
        }
        let atras = v.can_go_back().unwrap_or(false);
        let adelante = v.can_go_forward().unwrap_or(false);
        let titulo = if p.titulo.is_empty() { "Óxido".into() } else { format!("{} · Óxido", p.titulo) };
        #[cfg(windows)]
        let completa = {
            use wry::WebViewExtWindows;
            let mut si = Default::default();
            unsafe { v.webview().ContainsFullScreenElement(&mut si) }.is_ok() && si.as_bool()
        };
        #[cfg(not(windows))]
        let completa = false; // WebKitGTK maneja solo la pantalla completa.

        let pestanas: Vec<_> = self
            .pestanas
            .iter()
            .map(|p| {
                let url = if es_inicio(&p.url) { "" } else { &p.url };
                #[cfg(windows)]
                let (icono, suena, muda) = p.vista.as_ref().map_or_else(Default::default, |v| (motor::icono(v), motor::suena(v), motor::muda(v)));
                #[cfg(not(windows))]
                let (icono, suena, muda) = (String::new(), false, false);
                // Una pestaña apagada conserva el icono de su sitio.
                let icono = if icono.is_empty() { self.historial.icono(&p.url).to_string() } else { icono };
                serde_json::json!({"id": p.id, "titulo": p.titulo, "url": url, "cargando": p.cargando, "icono": icono, "suena": suena, "muda": muda})
            })
            .collect();
        let estado = serde_json::json!({
            "pestanas": pestanas, "activa": self.activa, "atras": atras, "adelante": adelante,
            "tienda": self.actual().is_some_and(|p| direccion::extension_de_tienda(&p.url).is_some()),
            "version": self.version_nueva, "actualizando": self.actualizando,
            "maximizada": self.ventana.is_maximized(), "fondo": self.ajustes.fondo,
        })
        .to_string();
        if estado != self.ultimo_estado {
            self.ventana.set_title(&titulo);
            self.en_barra(&format!("window.pintar && pintar({estado})"));
            self.ultimo_estado = estado;
        }
        if completa != self.completa {
            self.completa = completa;
            self.ventana.set_fullscreen(completa.then_some(Fullscreen::Borderless(None)));
            let _ = self.barra.as_ref().map(|b| b.set_visible(!completa));
            self.acomodar();
        }
    }

    fn marco_pagina(&self) -> Rect {
        // En Windows la lista de sugerencias tapa la página; GTK no apila vistas, así que ahí la empuja.
        let lista = if cfg!(windows) { 0.0 } else { self.alto_lista };
        marco(&self.ventana, if self.completa { 0.0 } else { ALTO_BARRA + lista }, None)
    }

    fn acomodar(&self) {
        let _ = self.barra.as_ref().map(|b| b.set_bounds(marco(&self.ventana, 0.0, Some(ALTO_BARRA + self.alto_lista))));
        if let Some(v) = self.actual().and_then(|p| p.vista.as_ref()) {
            let _ = v.set_bounds(self.marco_pagina());
        }
    }
}

const LADO_ICONO: u32 = 64;
fn dibujar_icono() -> Vec<u8> {
    // Un anillo cobrizo abierto con un punto verde pátina.
    let mut px = Vec::with_capacity(64 * 64 * 4);
    for y in 0..64 {
        for x in 0..64 {
            let (dx, dy) = (x as f32 - 31.5, y as f32 - 31.5);
            let r = dx.hypot(dy);
            let borde = |d: f32| (d.clamp(0.0, 1.0) * 255.0) as u8;
            let punto = 10.0 - (dx - 17.0).hypot(dy + 17.0);
            let hueco = (dx - 17.0).hypot(dy + 17.0) < 14.0;
            px.extend(if punto > 0.0 {
                [95, 191, 168, borde(punto)]
            } else if hueco {
                [0; 4]
            } else {
                [217, 119, 66, borde((r - 15.0).min(29.0 - r))]
            });
        }
    }
    px
}
fn icono() -> Option<Icon> {
    Icon::from_rgba(dibujar_icono(), LADO_ICONO, LADO_ICONO).ok()
}

/// El icono junto al reloj: un clic abre la ventana y el clic derecho permite salir del todo.
#[cfg(windows)]
fn crear_bandeja(proxy: &EventLoopProxy<Ev>) -> Result<tray_icon::TrayIcon, Box<dyn std::error::Error>> {
    use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent, menu::{Menu, MenuEvent, MenuItem}};
    let (p1, p2) = (proxy.clone(), proxy.clone());
    TrayIconEvent::set_event_handler(Some(move |e| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            let _ = p1.send_event(Ev::Mostrar);
        }
    }));
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        let _ = p2.send_event(match e.id.as_ref() {
            "salir" => Ev::Salir,
            "abrir" => Ev::Mostrar,
            otra => Ev::Menu(otra.into()),
        });
    })));
    let menu = Menu::with_items(&[
        &MenuItem::with_id("abrir", "Abrir Óxido", true, None),
        &MenuItem::with_id("salir", "Salir de Óxido", true, None),
    ])?;
    Ok(TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("Óxido")
        .with_icon(tray_icon::Icon::from_rgba(dibujar_icono(), LADO_ICONO, LADO_ICONO)?)
        .build()?)
}

fn carpeta_datos() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "LOCALAPPDATA" } else { "XDG_DATA_HOME" })
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("Oxido")
}

/// Si Óxido ya está abierto le deja el enlace en `enlaces/` y devuelve `None`.
/// Si no, devuelve el candado, que hay que conservar mientras viva el programa.
fn ser_unico(datos: &Path, url: Option<&str>) -> io::Result<Option<fs::File>> {
    let enlaces = datos.join("enlaces");
    fs::create_dir_all(&enlaces)?;
    let candado = fs::File::create(datos.join("abierto.lock"))?;
    match candado.try_lock() {
        Ok(()) => Ok(Some(candado)),
        Err(fs::TryLockError::WouldBlock) => {
            // Se escribe con otro nombre y se renombra para que nunca se lea a medias.
            let tmp = datos.join(format!("enlace-{}.tmp", std::process::id()));
            fs::write(&tmp, url.unwrap_or(""))?;
            fs::rename(tmp, enlaces.join(std::process::id().to_string()))?;
            Ok(None)
        }
        Err(fs::TryLockError::Error(e)) => Err(e),
    }
}

fn armar_barra<'a>(contexto: &'a mut WebContext, ventana: &Window, proxy: &EventLoopProxy<Ev>, primera: bool) -> WebViewBuilder<'a> {
    let p = proxy.clone();
    con_paginas(WebViewBuilder::new_with_web_context(contexto), primera)
        .with_url("oxido://localhost/barra")
        .with_bounds(marco(ventana, 0.0, Some(ALTO_BARRA)))
        .with_background_color((29, 26, 24, 255))
        .with_clipboard(true)
        .with_initialization_script(include_str!("atajos.js"))
        // La barra es la única vista con órdenes completas: que nunca salga de su página.
        .with_navigation_handler(|u| es_inicio(&u))
        .with_ipc_handler(move |m| {
            let _ = p.send_event(Ev::Barra(m.into_body()));
        })
}

fn iniciar(ventana: Window, proxy: EventLoopProxy<Ev>, url: Option<&str>) -> wry::Result<Navegador> {
    let mut contexto = WebContext::new(Some(carpeta_datos()));
    #[cfg(windows)]
    if let Err(e) = fs::write(carpeta_datos().join("motor.txt"), ventana::ARGUMENTOS) {
        eprintln!("Cotorra y Recado no van a compartir el motor: {e}");
    }
    let b = armar_barra(&mut contexto, &ventana, &proxy, true);
    #[cfg(target_os = "linux")]
    let (barra, caja) = {
        use gtk::prelude::*;
        use tao::platform::unix::WindowExtUnix;
        let caja = gtk::Fixed::new();
        ventana.default_vbox().unwrap().pack_start(&caja, true, true, 0);
        caja.show();
        (wry::WebViewBuilderExtUnix::build_gtk(b, &caja)?, caja)
    };
    #[cfg(not(target_os = "linux"))]
    let barra = {
        // Recién actualizado, el motor de la versión anterior puede seguir cerrándose con otras opciones.
        let mut r = b.build_as_child(&ventana);
        for _ in 0..20 {
            if r.is_ok() {
                break;
            }
            std::thread::sleep(SONDEO);
            r = armar_barra(&mut contexto, &ventana, &proxy, false).build_as_child(&ventana);
        }
        r?
    };

    let mut nav = Navegador {
        #[cfg(windows)]
        bandeja: crear_bandeja(&proxy).ok(),
        ventana,
        contexto,
        proxy,
        barra: Some(barra),
        fallos: 0,
        #[cfg(windows)]
        descargas: Default::default(),
        pestanas: vec![],
        activa: 0,
        siguiente_id: 1,
        cerradas: vec![],
        completa: false,
        version_nueva: None,
        actualizando: false,
        extensiones: Rc::new(Extensiones::new(carpeta_datos().join("extensiones"))),
        por_aceptar: None,
        de_tienda: None,
        historial: Historial::abrir(carpeta_datos().join("historial.json")),
        ajustes: Ajustes::abrir(carpeta_datos().join("ajustes.json")),
        sesion: String::new(),
        guardado: Instant::now(),
        alto_lista: 0.0,
        ultimo_estado: String::new(),
        #[cfg(target_os = "linux")]
        caja,
    };
    #[cfg(windows)]
    nav.barra.iter().for_each(|b| motor::avisos(b, !nav.ajustes.sin_avisos));
    nav.recuperar_sesion(url.is_none())?;
    // Sin enlace pedido, las pestañas pendientes (o la de inicio) las abre el primer pulso.
    if url.is_some() {
        nav.nueva(url)?;
    }
    Ok(nav)
}

/// Lo que wry no ofrece del motor. Si el WebView2 instalado es viejo y le falta algo, simplemente no se usa.
#[cfg(windows)]
mod motor {
    use super::{Ev, EventLoopProxy, WebView};
    use webview2_com::{AcceleratorKeyPressedEventHandler, Microsoft::Web::WebView2::Win32::*, take_pwstr};
    use windows_core::{BOOL, Interface, PWSTR};
    use wry::WebViewExtWindows;

    fn como<T: Interface>(v: &WebView) -> Option<T> {
        v.webview().cast().ok()
    }
    /// SmartScreen: páginas falsas y descargas poco conocidas. Vale desde la próxima página o descarga.
    pub fn avisos(v: &WebView, si: bool) {
        unsafe {
            if let Ok(a) = v.webview().Settings().and_then(|s| s.cast::<ICoreWebView2Settings8>()) {
                let _ = a.SetIsReputationCheckingRequired(si);
            }
        }
    }
    pub fn suena(v: &WebView) -> bool {
        let mut si = BOOL::default();
        como::<ICoreWebView2_8>(v).is_some_and(|w| unsafe { w.IsDocumentPlayingAudio(&mut si) }.is_ok() && si.as_bool())
    }
    pub fn muda(v: &WebView) -> bool {
        let mut si = BOOL::default();
        como::<ICoreWebView2_8>(v).is_some_and(|w| unsafe { w.IsMuted(&mut si) }.is_ok() && si.as_bool())
    }
    pub fn silenciar(v: &WebView, si: bool) {
        if let Some(w) = como::<ICoreWebView2_8>(v) {
            let _ = unsafe { w.SetIsMuted(si) };
        }
    }
    pub fn icono(v: &WebView) -> String {
        let mut t = PWSTR::null();
        match como::<ICoreWebView2_15>(v) {
            Some(w) if unsafe { w.FaviconUri(&mut t) }.is_ok() => take_pwstr(t),
            _ => String::new(),
        }
    }
    /// Con `poca`, el motor suelta lo guardado; la página sigue viva.
    pub fn memoria(v: &WebView, poca: bool) {
        if let Some(w) = como::<ICoreWebView2_19>(v) {
            let meta = if poca { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL };
            let _ = unsafe { w.SetMemoryUsageTargetLevel(meta) };
        }
    }
    /// Los atajos también con el foco dentro de un video o marco, donde `atajos.js` no llega.
    pub fn atajos(v: &WebView, id: u32, proxy: EventLoopProxy<Ev>) {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetKeyState(tecla: i32) -> i16;
        }
        let aviso = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
            let Some(a) = args else { return Ok(()) };
            let (mut tipo, mut tecla) = (Default::default(), 0);
            unsafe {
                a.KeyEventKind(&mut tipo)?;
                a.VirtualKey(&mut tecla)?;
            }
            let baja = |t| unsafe { GetKeyState(t) < 0 };
            if tipo == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                && let Some(o) = super::atajo(tecla, baja(0x11), baja(0x10), baja(0x12))
            {
                unsafe { a.SetHandled(true)? };
                let _ = proxy.send_event(Ev::Atajo(id, o));
            }
            Ok(())
        }));
        let _ = unsafe { v.controller().add_AcceleratorKeyPressed(&aviso, &mut Default::default()) };
    }
}

/// Orden para una tecla de Windows. Con Alt no: en teclados en español, Ctrl+Alt es AltGr.
#[cfg(any(windows, test))]
fn atajo(tecla: u32, ctrl: bool, shift: bool, alt: bool) -> Option<String> {
    let orden = match (char::from_u32(tecla)?, ctrl, shift) {
        _ if alt => return None,
        ('\u{74}', false, false) => "recargar", // F5
        ('\t', true, false) => "siguiente",
        ('\t', true, true) => "anterior",
        ('T', true, true) => "reabrir",
        ('T', true, false) => "nueva",
        ('W', true, false) => "cerrar",
        ('L', true, false) => "direccion",
        ('R', true, false) => "recargar",
        ('J', true, false) => "descargas",
        ('D', true, false) => "favorito",
        (n @ '1'..='9', true, false) => return Some(format!("pestana{n}")),
        _ => return None,
    };
    Some(orden.into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn atajos() {
        let a = |t, c, s, x| super::atajo(t, c, s, x);
        assert_eq!(a(0x54, true, false, false).as_deref(), Some("nueva"));
        assert_eq!(a(0x54, true, true, false).as_deref(), Some("reabrir"));
        assert_eq!(a(0x39, true, false, false).as_deref(), Some("pestana9"));
        assert_eq!(a(0x74, false, false, false).as_deref(), Some("recargar"));
        assert!(super::es_atajo("nueva") && super::es_atajo("pestana3") && !super::es_atajo("otras") && !super::es_atajo("cerrar 2"));
        // AltGr+2 escribe @, la T sola escribe una t y Ctrl+F es del motor.
        for x in [a(0x32, true, false, true), a(0x54, false, false, false), a(0x46, true, false, false)] {
            assert_eq!(x, None);
        }
    }
}

fn avisar_error(texto: &str) {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn MessageBoxW(v: *mut std::ffi::c_void, texto: *const u16, titulo: *const u16, tipo: u32) -> i32;
        }
        let ancho = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        unsafe { MessageBoxW(std::ptr::null_mut(), ancho(texto).as_ptr(), ancho("Óxido").as_ptr(), 0x10) };
    }
    #[cfg(not(windows))]
    eprintln!("{texto}");
}

fn main() {
    let url = std::env::args().nth(1).map(|a| direccion::desde_argumento(&a));
    let _candado = match ser_unico(&carpeta_datos(), url.as_deref()) {
        Ok(None) => return,
        Ok(candado) => candado,
        Err(e) => return avisar_error(&format!("No se pudo usar la carpeta de datos {}: {e}", carpeta_datos().display())),
    };
    let bucle = EventLoopBuilder::<Ev>::with_user_event().build();
    let constructor = WindowBuilder::new()
        .with_title("Óxido")
        .with_window_icon(icono())
        .with_inner_size(LogicalSize::new(1200.0, 780.0))
        .with_min_inner_size(LogicalSize::new(480.0, 320.0))
        .with_decorations(false);
    #[cfg(windows)]
    let constructor = {
        use tao::platform::windows::WindowBuilderExtWindows;
        // La sombra conserva los bordes invisibles para estirar la ventana.
        constructor.with_taskbar_icon(icono()).with_undecorated_shadow(true)
    };
    let ventana = constructor.build(&bucle).expect("no se pudo crear la ventana");
    let mut nav = match iniciar(ventana, bucle.create_proxy(), url.as_deref()) {
        Ok(n) => n,
        Err(e) => {
            return avisar_error(&format!(
                "No se pudo iniciar el motor web.\n\nInstala \"WebView2 Runtime\" desde la página de Microsoft y vuelve a abrir Óxido.\n\nDetalle: {e}"
            ));
        }
    };

    // Un hilo y no ControlFlow::WaitUntil, que en Linux no despierta sin otros eventos.
    let pulso = bucle.create_proxy();
    std::thread::spawn(move || {
        while pulso.send_event(Ev::Pulso).is_ok() {
            std::thread::sleep(SONDEO);
        }
    });
    let version = bucle.create_proxy();
    std::thread::spawn(move || {
        loop {
            if let Some(v) = actualizar::buscar()
                && version.send_event(Ev::VersionNueva(v)).is_err()
            {
                return;
            }
            std::thread::sleep(BUSCAR_VERSION);
        }
    });

    bucle.run(move |evento, _, flujo| {
        let _ = &_candado; // vive hasta que termina el programa
        *flujo = ControlFlow::Wait;
        let mut salir = Ok(false);
        match evento {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => salir = Ok(nav.esconder()),
            Event::WindowEvent { event: WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }, .. } => {
                nav.acomodar()
            }
            Event::UserEvent(ev) => {
                match ev {
                    // Los controles de la ventana solo se aceptan desde la barra, nunca desde una página.
                    Ev::Barra(o) => match o.as_str() {
                        "salir" => salir = Ok(nav.esconder()),
                        "minimizar" => nav.ventana.set_minimized(true),
                        "maximizar" => nav.ventana.set_maximized(!nav.ventana.is_maximized()),
                        "arrastrar" => drop(nav.ventana.drag_window()),
                        "estirar" => drop(nav.ventana.drag_resize_window(ResizeDirection::North)),
                        "actualizar" => nav.descargar_version(),
                        _ => salir = nav.orden(&o),
                    },
                    // Una página solo puede actuar sobre sí misma y mientras se ve.
                    Ev::Atajo(id, o) if id == nav.activa && es_atajo(&o) => salir = nav.orden(&o),
                    Ev::Atajo(..) => {}
                    Ev::Titulo(id, t) => {
                        if let Some(p) = nav.pestanas.iter_mut().find(|p| p.id == id) {
                            p.titulo = t;
                        }
                        nav.anotar(id);
                    }
                    Ev::Carga(id, c) => {
                        if let Some(p) = nav.pestanas.iter_mut().find(|p| p.id == id) {
                            p.cargando = c;
                        }
                        if !c {
                            nav.anotar(id);
                        }
                    }
                    Ev::Ocupada(id, si) => nav.apagar(id, si),
                    Ev::Extension(o) => salir = nav.extension(&o).map(|_| false),
                    Ev::ExtensionLista(r) => {
                        if let Some(l) = nav.por_aceptar.take() {
                            nav.extensiones.descartar(l);
                        }
                        let v = match r {
                            Ok(Some(l)) => {
                                let v = serde_json::json!({"aceptar": l.ficha});
                                nav.por_aceptar = Some(l);
                                v
                            }
                            Ok(None) => serde_json::json!({}),
                            Err(e) => serde_json::json!({"error": e.to_string()}),
                        };
                        nav.avisar_extensiones(&v);
                    }
                    Ev::ExtensionAviso(v, relistar) => {
                        nav.avisar_extensiones(&v);
                        if relistar {
                            nav.listar_extensiones();
                        }
                    }
                    Ev::VersionNueva(v) => nav.version_nueva = Some(v),
                    Ev::InstaladorListo(r) => match r.and_then(|i| nav.instalar(&i)) {
                        Ok(()) => salir = Ok(true),
                        Err(e) => {
                            nav.actualizando = false;
                            avisar_error(&format!("No se pudo actualizar. Puedes intentarlo de nuevo.\n\nDetalle: {e}"));
                        }
                    },
                    Ev::Inicio(id, o) => salir = nav.inicio(id, &o).map(|_| false),
                    Ev::Similares(de, n, l) => {
                        let vista = de.map_or(nav.barra.as_ref(), |id| nav.en_inicio(id));
                        let _ = vista.map(|v| v.evaluate_script(&format!("window.similares && similares({n}, {})", serde_json::Value::from(l))));
                    }
                    #[cfg(windows)]
                    Ev::Mostrar => nav.mostrar(),
                    #[cfg(windows)]
                    Ev::Salir => salir = Ok(true),
                    #[cfg(windows)]
                    Ev::Menu(o) => salir = nav.orden(&o),
                    Ev::Pulso => {
                        nav.despertar();
                        if nav.guardado.elapsed() > Duration::from_secs(10) {
                            nav.guardar_historial();
                            nav.ahorrar();
                        }
                        salir = nav.recibir_enlaces().map(|_| false);
                    }
                    Ev::Abrir(url) => salir = nav.nueva(Some(&url)).map(|_| false),
                }
                nav.sincronizar();
            }
            _ => {}
        }
        match salir {
            Ok(true) => {
                nav.guardar_historial();
                // Sin esto el icono queda junto al reloj hasta pasarle el mouse por encima.
                #[cfg(windows)]
                drop(nav.bandeja.take());
                *flujo = ControlFlow::Exit
            }
            Ok(false) => {}
            Err(e) => avisar_error(&format!("Algo falló: {e}")),
        }
    });
}
