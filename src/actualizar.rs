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

/// Usa el curl que trae Windows, con ruta completa para no ejecutar otro que se llame igual.
fn curl(archivo: &str, args: &[&std::ffi::OsStr]) -> io::Result<Vec<u8>> {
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
    // Solo las compilaciones de prueba pueden cambiar la fuente.
    let prueba = if cfg!(debug_assertions) { std::env::var("OXIDO_FUENTE").ok() } else { None };
    c.args(["-q", "--fail", "--silent", "--show-error", "--connect-timeout", "15", "--max-time", "600"]);
    if prueba.is_none() {
        c.args(["--proto", "=https"]);
    }
    let s = c.args(args).arg(format!("{}/{archivo}", prueba.as_deref().unwrap_or(FUENTE))).output()?;
    if s.status.success() { Ok(s.stdout) } else { Err(io::Error::other(String::from_utf8_lossy(&s.stderr).into_owned())) }
}

pub fn buscar() -> Option<String> {
    let texto = curl("version.txt", &[]).ok()?; // sin internet se reintenta en la próxima vuelta
    mas_nueva(&String::from_utf8_lossy(&texto), env!("CARGO_PKG_VERSION"))
}

pub fn descargar(version: &str, destino: &Path) -> io::Result<()> {
    curl(&format!("Instalar-Oxido-{version}.exe"), &["--output".as_ref(), destino.as_os_str()]).map(drop)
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
