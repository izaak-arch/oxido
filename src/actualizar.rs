//! Busca versiones nuevas en GitHub y descarga el instalador. Nada se instala sin que lo pida la persona.
use std::{io, path::Path, process::Command};

const FUENTE: &str = "https://raw.githubusercontent.com/izaak-arch/oxido/main/publicado";

type Version = (u32, u32, u32);

fn leer(texto: &str) -> Option<Version> {
    let mut n = texto.trim().split('.').map(|x| x.parse().ok());
    let v = (n.next()??, n.next()??, n.next()??);
    n.next().is_none().then_some(v)
}

/// Solo devuelve algo si lo publicado es más nuevo. Reescribe los números: el texto recibido no se usa tal cual.
fn mas_nueva(publicada: &str, instalada: &str) -> Option<String> {
    let v = leer(publicada)?;
    (v > leer(instalada)?).then(|| format!("{}.{}.{}", v.0, v.1, v.2))
}

/// Solo las compilaciones de prueba pueden cambiar de dónde se descarga.
fn prueba() -> Option<String> {
    if cfg!(debug_assertions) { std::env::var("OXIDO_FUENTE").ok() } else { None }
}
fn publicado(archivo: &str) -> String {
    format!("{}/{archivo}", prueba().as_deref().unwrap_or(FUENTE))
}

/// Baja una extensión de la Chrome Web Store por el mismo servicio que usa Chrome para actualizarlas.
pub fn descargar_extension(id: &str, version_motor: &str, destino: &Path) -> io::Result<()> {
    let url = match prueba() {
        Some(p) => format!("{p}/{id}.crx"),
        None => format!(
            "https://clients2.google.com/service/update2/crx?response=redirect&prodversion={version_motor}&acceptformat=crx3&x=id%3D{id}%26uc"
        ),
    };
    curl(&url, &["--output".as_ref(), destino.as_os_str()]).map(drop)
}

/// Búsquedas parecidas a lo escrito, según Google. Si falla, simplemente no hay.
pub fn similares(texto: &str) -> Vec<String> {
    let q = crate::direccion::codificar(texto);
    let url = match prueba() {
        Some(p) => format!("{p}/similares.json?q={q}"),
        None => format!("https://suggestqueries.google.com/complete/search?client=firefox&ie=utf-8&oe=utf-8&q={q}"),
    };
    let r = curl(&url, &["--max-time".as_ref(), "4".as_ref()]).unwrap_or_default();
    let v: serde_json::Value = serde_json::from_slice(&r).unwrap_or_default();
    v[1].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(String::from)).take(6).collect()
}

/// Usa el curl que trae Windows, con ruta completa para no ejecutar otro que se llame igual.
fn curl(url: &str, args: &[&std::ffi::OsStr]) -> io::Result<Vec<u8>> {
    #[cfg(windows)]
    let mut c = {
        use std::os::windows::process::CommandExt;
        let raiz = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let mut c = Command::new(Path::new(&raiz).join("System32").join("curl.exe"));
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        c
    };
    #[cfg(not(windows))]
    let mut c = Command::new("curl");
    c.args(["-q", "--fail", "--silent", "--show-error", "--connect-timeout", "15", "--max-time", "600"]);
    if prueba().is_none() {
        c.args(["--location", "--proto", "=https"]);
    }
    let s = c.args(args).arg(url).output()?;
    if s.status.success() { Ok(s.stdout) } else { Err(io::Error::other(String::from_utf8_lossy(&s.stderr).into_owned())) }
}

pub fn buscar() -> Option<String> {
    let texto = curl(&publicado("version.txt"), &[]).ok()?; // sin internet se reintenta en la próxima vuelta
    mas_nueva(&String::from_utf8_lossy(&texto), env!("CARGO_PKG_VERSION"))
}

pub fn descargar(version: &str, destino: &Path) -> io::Result<()> {
    curl(&publicado(&format!("Instalar-Oxido-{version}.exe")), &["--output".as_ref(), destino.as_os_str()]).map(drop)
}

#[cfg(test)]
mod tests {
    use super::mas_nueva;

    #[test]
    fn versiones() {
        assert_eq!(mas_nueva("0.10.0\n", "0.9.9").as_deref(), Some("0.10.0"));
        for publicada in ["0.9.9", "0.9.8", "", "1.0", "1.0.0.0", "1.0.0/../x", "<html>"] {
            assert_eq!(mas_nueva(publicada, "0.9.9"), None);
        }
    }
}
