//! Lo que se elige en la página de ajustes. Se guarda en `ajustes.json`.
use serde_json::{Value, json};
use std::{fs, io, path::PathBuf};

pub struct Ajustes {
    ruta: PathBuf,
    /// Abrir las pestañas de la última vez.
    pub recuperar: bool,
    /// Seguir abierto al cerrar la ventana.
    pub fondo: bool,
    /// Pausar las pestañas que llevan rato sin verse.
    pub dormir: bool,
    /// Apagar SmartScreen, que es quien pregunta si conservar cada programa descargado.
    pub sin_avisos: bool,
}

impl Ajustes {
    pub fn abrir(ruta: PathBuf) -> Self {
        let v: Value = fs::read(&ruta).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let si = |n: &str, d| v[n].as_bool().unwrap_or(d);
        Ajustes { recuperar: si("recuperar", true), fondo: si("fondo", true), dormir: si("dormir", true), sin_avisos: si("sin_avisos", false), ruta }
    }
    pub fn json(&self) -> Value {
        json!({"recuperar": self.recuperar, "fondo": self.fondo, "dormir": self.dormir, "sin_avisos": self.sin_avisos})
    }
    pub fn poner(&mut self, nombre: &str, si: bool) -> io::Result<()> {
        *match nombre {
            "recuperar" => &mut self.recuperar,
            "fondo" => &mut self.fondo,
            "dormir" => &mut self.dormir,
            "sin_avisos" => &mut self.sin_avisos,
            _ => return Ok(()),
        } = si;
        fs::write(&self.ruta, self.json().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guarda_y_parte_con_smartscreen() {
        let ruta = std::env::temp_dir().join(format!("oxido-ajustes-{}.json", std::process::id()));
        fs::write(&ruta, "roto").unwrap();
        let mut a = Ajustes::abrir(ruta.clone());
        assert!(a.recuperar && a.fondo && a.dormir && !a.sin_avisos);
        a.poner("dormir", false).unwrap();
        a.poner("otra", true).unwrap();
        assert_eq!(Ajustes::abrir(ruta.clone()).json(), json!({"recuperar": true, "fondo": true, "dormir": false, "sin_avisos": false}));
        fs::remove_file(ruta).unwrap();
    }
}
