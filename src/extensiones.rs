//! Prepara extensiones de Chrome y las maneja con WebView2. Cada una vive en su carpeta dentro de `extensiones/`,
//! porque el motor la lee desde ahí cada vez que se abre Óxido.
use serde_json::{Map, Value, json};
use std::{fs, io, path::{Component, Path, PathBuf}, process::Command};

pub struct Extensiones {
    base: PathBuf,
}

/// Lista ya copiada, a la espera de que la persona acepte los permisos.
pub struct Lista {
    pub carpeta: PathBuf,
    pub ficha: Value,
}

fn mal<T>(t: &str) -> io::Result<T> {
    Err(io::Error::other(t))
}

fn leer_json(p: &Path) -> io::Result<Value> {
    let t = fs::read_to_string(p)?;
    serde_json::from_str(t.trim_start_matches('\u{feff}')).map_err(|e| io::Error::other(format!("{} no se entiende: {e}", p.display())))
}

/// El manifiesto está en la carpeta o, en muchos .zip, dentro de una única subcarpeta.
fn raiz(c: &Path) -> Option<PathBuf> {
    if c.join("manifest.json").is_file() {
        return Some(c.into());
    }
    let dentro: Vec<_> = fs::read_dir(c).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dentro.into_iter().find(|p| p.join("manifest.json").is_file())
}

fn copiar(de: &Path, a: &Path) -> io::Result<()> {
    fs::create_dir_all(a)?;
    for e in fs::read_dir(de)?.flatten() {
        let (t, destino) = (e.file_type()?, a.join(e.file_name()));
        if t.is_dir() {
            copiar(&e.path(), &destino)?;
        } else if t.is_file() {
            fs::copy(e.path(), destino)?;
        }
    }
    Ok(())
}

/// Un .crx es un .zip con una firma delante.
fn sin_firma(b: &[u8]) -> Option<&[u8]> {
    if !b.starts_with(b"Cr24") {
        return b.starts_with(b"PK").then_some(b);
    }
    let n = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize);
    let desde = if n(4)? == 3 { 12usize.checked_add(n(8)?)? } else { 16usize.checked_add(n(8)?)?.checked_add(n(12)?)? };
    b.get(desde..).filter(|z| z.starts_with(b"PK"))
}

/// Usa el tar que trae Windows, que también abre .zip y no deja salir archivos de la carpeta.
fn descomprimir(zip: &Path, a: &Path) -> io::Result<()> {
    #[cfg(windows)]
    let mut c = {
        use std::os::windows::process::CommandExt;
        let r = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let mut c = Command::new(Path::new(&r).join("System32").join("tar.exe"));
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        c
    };
    #[cfg(not(windows))]
    let mut c = Command::new("bsdtar");
    if c.arg("-xf").arg(zip).arg("-C").arg(a).output()?.status.success() { Ok(()) } else { mal("no se pudo descomprimir el archivo") }
}

fn textos(v: &Value) -> impl Iterator<Item = &str> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str)
}

/// Los nombres pueden venir como `__MSG_clave__`, con el texto en `_locales`.
fn traducir(c: &Path, m: &Value, t: &str) -> String {
    let Some(clave) = t.strip_prefix("__MSG_").and_then(|t| t.strip_suffix("__")) else { return t.into() };
    ["es", "es_419", m["default_locale"].as_str().unwrap_or("en")]
        .iter()
        .filter(|i| i.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .filter_map(|i| leer_json(&c.join("_locales").join(i).join("messages.json")).ok())
        .find_map(|v| v.as_object()?.iter().find(|(k, _)| k.eq_ignore_ascii_case(clave))?.1["message"].as_str().map(String::from))
        .unwrap_or_else(|| "Extensión sin nombre".into())
}

fn permisos(m: &Value) -> Vec<String> {
    let mut r = vec![];
    let guiones = m["content_scripts"].as_array().into_iter().flatten().flat_map(|c| textos(&c["matches"]));
    let mut sitios: Vec<_> = textos(&m["host_permissions"]).chain(guiones).collect();
    sitios.sort();
    sitios.dedup();
    if sitios.iter().any(|s| *s == "<all_urls>" || s.split("://").nth(1).is_some_and(|h| h.starts_with("*/"))) {
        r.push("Leer y cambiar lo que ves en todas las páginas, incluido lo que escribes".into());
    } else if !sitios.is_empty() {
        r.push(format!("Leer y cambiar lo que ves en: {}", sitios.join(", ")));
    }
    let mut otros = vec![];
    for p in textos(&m["permissions"]) {
        r.push(match p {
            "tabs" | "webNavigation" => "Ver qué páginas abres",
            "history" => "Ver y borrar tu historial",
            "cookies" => "Usar las sesiones que tienes iniciadas",
            "downloads" => "Manejar tus descargas",
            "clipboardRead" => "Leer lo que copias",
            "nativeMessaging" => "Hablar con programas instalados en tu PC",
            "proxy" => "Cambiar por dónde sale tu conexión",
            "debugger" => "Controlar las páginas por completo",
            "geolocation" => "Saber dónde estás",
            "management" => "Manejar tus otras extensiones",
            _ => {
                otros.push(p);
                continue;
            }
        }.into());
    }
    if !otros.is_empty() {
        r.push(format!("Permisos menores: {}", otros.join(", ")));
    }
    r.dedup();
    r
}

/// Ruta de una página de la extensión, solo si es un archivo suyo.
fn pagina<'a>(c: &Path, v: &'a Value) -> Option<&'a str> {
    let p = v.as_str()?.trim_start_matches('/');
    let archivo = Path::new(p.split(['?', '#']).next()?);
    (archivo.components().all(|x| matches!(x, Component::Normal(_))) && c.join(archivo).is_file()).then_some(p)
}

pub fn elegir(archivo: bool) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let d = rfd::FileDialog::new();
        if archivo { d.add_filter("Extensión (.zip, .crx)", &["zip", "crx"]).pick_file() } else { d.pick_folder() }
    }
    #[cfg(not(windows))]
    std::env::var_os(if archivo { "OXIDO_EXT_ARCHIVO" } else { "OXIDO_EXT_CARPETA" }).map(PathBuf::from)
}

impl Extensiones {
    pub fn new(base: PathBuf) -> Self {
        // Lo que quedó sin aceptar la última vez no sirve.
        for e in fs::read_dir(&base).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("nueva-")) {
            let _ = fs::remove_dir_all(e.path());
        }
        Extensiones { base }
    }
    /// Para preparar desde otro hilo, sin repetir la limpieza del arranque.
    pub fn con_base(base: PathBuf) -> Self {
        Extensiones { base }
    }
    pub fn base(&self) -> &Path {
        &self.base
    }

    fn indice(&self) -> Map<String, Value> {
        leer_json(&self.base.join("indice.json")).ok().and_then(|v| v.as_object().cloned()).unwrap_or_default()
    }
    fn guardar(&self, i: &Map<String, Value>) -> io::Result<()> {
        let tmp = self.base.join("indice.tmp");
        fs::write(&tmp, serde_json::to_vec(i)?)?;
        fs::rename(tmp, self.base.join("indice.json"))
    }
    /// Borra la carpeta propia de una extensión, nunca algo fuera de `extensiones/`.
    fn borrar_carpeta(&self, c: &Path) {
        if let Some(Component::Normal(n)) = c.strip_prefix(&self.base).ok().and_then(|r| r.components().next()) {
            let _ = fs::remove_dir_all(self.base.join(n)); // si algo está en uso queda basura, no un error
        }
    }
    pub fn descartar(&self, l: Lista) {
        self.borrar_carpeta(&l.carpeta);
    }

    /// Anota la extensión ya instalada con el id que le dio el motor.
    pub fn anotar(&self, id: &str, carpeta: &Path) -> io::Result<()> {
        let mut i = self.indice();
        if let Some(v) = i.insert(id.into(), json!({"carpeta": carpeta, "activa": true}))
            && let Some(vieja) = v["carpeta"].as_str().map(Path::new).filter(|v| *v != carpeta)
        {
            self.borrar_carpeta(vieja);
        }
        self.guardar(&i)
    }
    pub fn olvidar(&self, id: &str) -> io::Result<()> {
        let mut i = self.indice();
        if let Some(c) = i.remove(id).and_then(|v| v["carpeta"].as_str().map(PathBuf::from)) {
            self.borrar_carpeta(&c);
        }
        self.guardar(&i)
    }

    /// Dirección de la ventanita (`popup`) o de las opciones de una extensión instalada.
    pub fn direccion(&self, id: &str, popup: bool) -> Option<String> {
        let c = PathBuf::from(self.indice().get(id)?["carpeta"].as_str()?);
        let m = leer_json(&c.join("manifest.json")).ok()?;
        let p = if popup { pagina(&c, &m["action"]["default_popup"]) } else { pagina(&c, &m["options_ui"]["page"]).or_else(|| pagina(&c, &m["options_page"])) };
        Some(format!("chrome-extension://{id}/{}", p?))
    }

    /// `activas` dice, según el motor, cuáles están instaladas y si funcionan. Las internas de Edge no están en el índice.
    pub fn fichas(&self, activas: &[(String, bool)]) -> Value {
        let i = self.indice();
        activas.iter().filter_map(|(id, activa)| {
            let c = PathBuf::from(i.get(id)?["carpeta"].as_str()?);
            let m = leer_json(&c.join("manifest.json")).unwrap_or_default();
            let (popup, opciones) = (self.direccion(id, true).is_some(), self.direccion(id, false).is_some());
            Some(json!({"id": id, "activa": activa, "popup": popup, "opciones": opciones, "ficha": ficha(&c, &m)}))
        }).collect()
    }

    pub fn de_tienda(&self, id: &str) -> io::Result<Lista> {
        fs::create_dir_all(&self.base)?;
        // La tienda solo entrega extensiones compatibles con la versión del motor que se le diga.
        let version = wry::webview_version().ok().and_then(|v| v.split_whitespace().next().map(String::from)).filter(|v| v.chars().all(|c| c.is_ascii_digit() || c == '.')).unwrap_or_else(|| "140.0.0.0".into());
        let crx = self.base.join("nueva.crx");
        let r = crate::actualizar::descargar_extension(id, &version, &crx)
            .map_err(|e| io::Error::other(format!("No se pudo descargar de la tienda: {e}")))
            // Sin versión compatible la tienda responde bien, pero sin archivo.
            .and_then(|_| if fs::metadata(&crx).is_ok_and(|m| m.len() > 0) { self.preparar(&crx) } else { mal("La tienda no entregó esta extensión. Puede que no sea compatible con el motor de Óxido.") });
        let _ = fs::remove_file(&crx);
        r
    }

    /// Copia o descomprime lo elegido y revisa que el motor lo pueda usar.
    pub fn preparar(&self, origen: &Path) -> io::Result<Lista> {
        let marca = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let destino = self.base.join(format!("nueva-{marca}"));
        let r = self.llenar(origen, &destino);
        if r.is_err() {
            let _ = fs::remove_dir_all(&destino);
        }
        r
    }
    fn llenar(&self, origen: &Path, destino: &Path) -> io::Result<Lista> {
        const FALTA: &str = "Ahí no hay una extensión: falta el archivo manifest.json.";
        fs::create_dir_all(destino)?;
        if origen.is_dir() {
            // Se mira antes de copiar, para no traerse una carpeta enorme elegida por error.
            copiar(&raiz(origen).ok_or_else(|| io::Error::other(FALTA))?, destino)?;
        } else {
            let b = fs::read(origen)?;
            let Some(z) = sin_firma(&b) else { return mal("Ese archivo no es un .zip ni un .crx válido.") };
            let zip = self.base.join("nueva.tmp");
            fs::write(&zip, z)?;
            let r = descomprimir(&zip, destino);
            let _ = fs::remove_file(&zip);
            r?;
        }
        let Some(c) = raiz(destino) else { return mal(FALTA) };
        let m = leer_json(&c.join("manifest.json"))?;
        if !m["theme"].is_null() {
            return mal("Eso es un tema de Chrome, y Óxido no usa temas.");
        }
        if m["manifest_version"] != 3 {
            return mal("Es una extensión antigua (Manifest V2) y el motor ya no las acepta. Busca una versión más nueva.");
        }
        // La tienda agrega esta carpeta y el motor la rechaza al cargar desde el disco.
        let _ = fs::remove_dir_all(c.join("_metadata"));
        // Sale del nombre provisorio para que la limpieza del arranque no la toque.
        let fijo = destino.with_file_name(destino.file_name().unwrap_or_default().to_string_lossy().replacen("nueva-", "ext-", 1));
        fs::rename(destino, &fijo)?;
        let c = fijo.join(c.strip_prefix(destino).unwrap_or(Path::new("")));
        // `join("")` agrega una barra final que cambiaría la ruta.
        let carpeta: PathBuf = c.components().collect();
        Ok(Lista { ficha: ficha(&carpeta, &m), carpeta })
    }
}

fn ficha(c: &Path, m: &Value) -> Value {
    let t = |k: &str| m[k].as_str().map(|t| traducir(c, m, t)).unwrap_or_default();
    json!({"nombre": t("name"), "que": t("description"), "version": m["version"], "permisos": permisos(m)})
}

#[cfg(windows)]
pub mod motor {
    use std::path::Path;
    use webview2_com::{
        BrowserExtensionEnableCompletedHandler, BrowserExtensionRemoveCompletedHandler, Microsoft::Web::WebView2::Win32::*,
        ProfileAddBrowserExtensionCompletedHandler, ProfileGetBrowserExtensionsCompletedHandler, take_pwstr,
    };
    use windows_core::{BOOL, HSTRING, Interface, PWSTR, Result};

    fn perfil(v: &wry::WebView) -> Result<ICoreWebView2Profile7> {
        unsafe { wry::WebViewExtWindows::webview(v).cast::<ICoreWebView2_13>()?.Profile()?.cast() }
    }
    fn id(e: &ICoreWebView2BrowserExtension) -> Result<String> {
        let mut t = PWSTR::null();
        unsafe { e.Id(&mut t)? };
        Ok(take_pwstr(t))
    }
    fn todas(v: &wry::WebView, listo: impl FnOnce(Result<Vec<ICoreWebView2BrowserExtension>>) + 'static) -> Result<()> {
        let h = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |r, l| {
            listo(r.and_then(|_| {
                let Some(l) = l else { return Ok(vec![]) };
                let mut n = 0;
                unsafe { l.Count(&mut n)? };
                (0..n).map(|i| unsafe { l.GetValueAtIndex(i) }).collect()
            }));
            Ok(())
        }));
        unsafe { perfil(v)?.GetBrowserExtensions(&h) }
    }

    pub fn listar(v: &wry::WebView, listo: impl FnOnce(Result<Vec<(String, bool)>>) + 'static) -> Result<()> {
        todas(v, move |l| {
            listo(l.and_then(|l| {
                l.iter().map(|e| {
                    let mut si = BOOL::default();
                    unsafe { e.IsEnabled(&mut si)? };
                    Ok((id(e)?, si.as_bool()))
                }).collect()
            }))
        })
    }
    pub fn agregar(v: &wry::WebView, carpeta: &Path, listo: impl FnOnce(Result<String>) + 'static) -> Result<()> {
        let h = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |r, e| {
            listo(r.and_then(|_| id(&e.ok_or_else(windows_core::Error::empty)?)));
            Ok(())
        }));
        unsafe { perfil(v)?.AddBrowserExtension(&HSTRING::from(carpeta), &h) }
    }
    /// `Some`: activar o desactivar. `None`: quitar.
    pub fn cambiar(v: &wry::WebView, cual: String, activa: Option<bool>, listo: impl FnOnce(Result<()>) + 'static) -> Result<()> {
        todas(v, move |l| {
            let l = match l {
                Ok(l) => l,
                Err(e) => return listo(Err(e)),
            };
            let Some(e) = l.into_iter().find(|e| id(e).is_ok_and(|i| i == cual)) else { return listo(Ok(())) };
            // El aviso se entrega una sola vez: desde el motor si aceptó la orden, o aquí si la rechazó.
            let listo = std::rc::Rc::new(std::cell::Cell::new(Some(listo)));
            let otro = listo.clone();
            let fin = move |r| {
                if let Some(f) = otro.take() {
                    f(r)
                }
                Ok(())
            };
            let r = unsafe {
                match activa {
                    Some(a) => e.Enable(a, &BrowserExtensionEnableCompletedHandler::create(Box::new(fin))),
                    None => e.Remove(&BrowserExtensionRemoveCompletedHandler::create(Box::new(fin))),
                }
            };
            if let (Err(e), Some(f)) = (r, listo.take()) {
                f(Err(e));
            }
        })
    }
}

/// Fuera de Windows no hay motor de extensiones: se imita con el índice para poder probar la página.
#[cfg(not(windows))]
pub mod motor {
    use super::*;
    type Result<T> = io::Result<T>;

    fn e() -> Extensiones {
        Extensiones { base: crate::carpeta_datos().join("extensiones") }
    }
    pub fn listar(_: &wry::WebView, listo: impl FnOnce(Result<Vec<(String, bool)>>) + 'static) -> Result<()> {
        listo(Ok(e().indice().iter().map(|(k, v)| (k.clone(), v["activa"] == true)).collect()));
        Ok(())
    }
    pub fn agregar(_: &wry::WebView, c: &Path, listo: impl FnOnce(Result<String>) + 'static) -> Result<()> {
        listo(Ok(c.to_string_lossy().bytes().rev().take(32).map(|b| (b'a' + b % 16) as char).collect()));
        Ok(())
    }
    pub fn cambiar(_: &wry::WebView, cual: String, activa: Option<bool>, listo: impl FnOnce(Result<()>) + 'static) -> Result<()> {
        if let Some(a) = activa {
            let mut i = e().indice();
            i[&cual]["activa"] = a.into();
            e().guardar(&i)?;
        }
        listo(Ok(()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepara_revisa_y_borra() {
        let b = std::env::temp_dir().join(format!("oxido-ext-{}", std::process::id()));
        let _ = fs::remove_dir_all(&b);
        let origen = b.join("origen");
        let poner = |r: &str, t: &str| {
            let p = origen.join(r);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, t).unwrap();
        };
        let e = Extensiones::new(b.join("extensiones"));
        assert!(e.preparar(&{ fs::create_dir_all(&origen).unwrap(); origen.clone() }).is_err());
        poner("manifest.json", r#"{"manifest_version":2,"name":"Vieja"}"#);
        assert!(e.preparar(&origen).err().unwrap().to_string().contains("antigua"));
        poner("manifest.json", "\u{feff}{\"manifest_version\":3,\"name\":\"__MSG_n__\",\"version\":\"1.2\",\"default_locale\":\"en\",\"permissions\":[\"tabs\",\"storage\"],\"host_permissions\":[\"<all_urls>\"],\"action\":{\"default_popup\":\"/p/a.html?x=1\"},\"options_page\":\"../fuera.html\"}");
        poner("_locales/en/messages.json", r#"{"N":{"message":"Prueba"}}"#);
        poner("_metadata/x", "");
        poner("p/a.html", "");
        fs::write(b.join("fuera.html"), "").unwrap();

        // Dentro de un .crx: firma, y todo en una subcarpeta.
        let zip = b.join("x.zip");
        assert!(Command::new("bsdtar").args(["--format", "zip", "-cf"]).arg(&zip).arg("-C").arg(&b).arg("origen").status().unwrap().success());
        let mut crx = b"Cr24\x03\0\0\0\x05\0\0\0firma".to_vec();
        crx.extend(fs::read(&zip).unwrap());
        fs::write(b.join("x.crx"), crx).unwrap();

        for de in [origen.clone(), zip, b.join("x.crx")] {
            let l = e.preparar(&de).unwrap();
            assert_eq!((&l.ficha["nombre"], &l.ficha["version"]), (&json!("Prueba"), &json!("1.2")));
            assert_eq!(l.ficha["permisos"].as_array().unwrap().len(), 3);
            assert!(!l.carpeta.join("_metadata").exists());
            e.anotar("abc", &l.carpeta).unwrap(); // la siguiente reemplaza a la anterior
        }
        assert_eq!(fs::read_dir(e.base()).unwrap().count(), 2, "una carpeta y el índice");
        assert_eq!(e.direccion("abc", true).unwrap(), "chrome-extension://abc/p/a.html?x=1");
        assert_eq!(e.direccion("abc", false), None);
        assert_eq!(e.fichas(&[("abc".into(), false), ("interna".into(), true)]).as_array().unwrap().len(), 1);
        e.olvidar("abc").unwrap();
        assert_eq!(fs::read_dir(e.base()).unwrap().count(), 1);
        fs::remove_dir_all(&b).unwrap();
    }

    #[test]
    fn archivos_rotos() {
        assert_eq!(sin_firma(b"Cr24\x03\0\0\0\xff\xff\xff\xff"), None);
        assert_eq!(sin_firma(b"Cr24"), None);
        assert_eq!(sin_firma(b"<html>"), None);
        assert_eq!(permisos(&json!({"content_scripts": [{"matches": ["*://*.a.cl/*"]}]})), ["Leer y cambiar lo que ves en: *://*.a.cl/*"]);
    }
}
