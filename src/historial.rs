//! Lo que se buscó y visitó. Se guarda solo en este PC, en `historial.json`.
use crate::direccion;
use serde_json::{Value, json};
use std::{collections::HashMap, fs, io, path::PathBuf, time::{SystemTime, UNIX_EPOCH}};

const MAXIMO: usize = 2000;

#[derive(Clone, Debug, PartialEq)]
struct Entrada {
    busqueda: bool,
    /// Dirección de la página o texto buscado.
    que: String,
    titulo: String,
    veces: u64,
    ultima: u64,
}

pub struct Historial {
    ruta: PathBuf,
    lista: Vec<Entrada>,
    /// Dirección del icono de cada sitio.
    iconos: HashMap<String, String>,
    /// Pedir a Google búsquedas parecidas mientras se escribe.
    pub similares: bool,
    pendiente: bool,
}

/// Minúsculas y sin acentos, para que «camion» encuentre «Camión».
fn simple(t: &str) -> String {
    t.to_lowercase().chars().map(|c| match c {
        'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        'ñ' => 'n',
        c => c,
    }).collect()
}

/// Como se escribe a mano: sin https:// ni www.
fn corta(url: &str) -> &str {
    let u = url.split_once("://").map_or(url, |x| x.1);
    u.strip_prefix("www.").unwrap_or(u)
}

fn sitio(url: &str) -> &str {
    corta(url).split(['/', '?']).next().unwrap_or("")
}

impl Historial {
    pub fn abrir(ruta: PathBuf) -> Self {
        let v: Value = fs::read(&ruta).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let lista = v["lista"].as_array().into_iter().flatten().filter_map(|e| {
            Some(Entrada {
                busqueda: e["b"].as_bool()?,
                que: e["q"].as_str()?.into(),
                titulo: e["t"].as_str()?.into(),
                veces: e["n"].as_u64()?,
                ultima: e["f"].as_u64()?,
            })
        }).collect();
        let iconos = v["iconos"].as_object().into_iter().flatten().filter_map(|(h, i)| Some((h.clone(), i.as_str()?.into()))).collect();
        Historial { ruta, lista, iconos, similares: v["similares"].as_bool().unwrap_or(true), pendiente: false }
    }

    pub fn guardar(&mut self) -> io::Result<()> {
        if !std::mem::take(&mut self.pendiente) {
            return Ok(());
        }
        // Al olvidar un sitio se va también su icono.
        let sitios: std::collections::HashSet<_> = self.lista.iter().filter(|e| !e.busqueda).map(|e| sitio(&e.que)).collect();
        self.iconos.retain(|h, _| sitios.contains(h.as_str()));
        let l: Vec<_> = self.lista.iter().map(|e| json!({"b": e.busqueda, "q": e.que, "t": e.titulo, "n": e.veces, "f": e.ultima})).collect();
        let tmp = self.ruta.with_extension("tmp");
        fs::write(&tmp, json!({"similares": self.similares, "lista": l, "iconos": self.iconos}).to_string())?;
        fs::rename(tmp, &self.ruta)
    }

    fn ahora() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
    }

    /// Anota una página. `nueva` es falso cuando solo cambió el título de la que ya estaba abierta.
    pub fn visitar(&mut self, url: &str, titulo: &str, nueva: bool) {
        let url = url.split('#').next().unwrap_or(url);
        if !(url.starts_with("https://") || url.starts_with("http://")) || url.len() > 2000 {
            return;
        }
        let (busqueda, que, titulo) = match direccion::texto_buscado(url) {
            Some(t) => (true, t, ""),
            None => (false, url.to_string(), titulo),
        };
        let f = Self::ahora();
        match self.lista.iter_mut().find(|e| e.busqueda == busqueda && e.que == que) {
            Some(e) => {
                if nueva {
                    e.veces += 1;
                    e.ultima = f;
                }
                if !titulo.is_empty() {
                    e.titulo = titulo.into();
                }
            }
            None => self.lista.push(Entrada { busqueda, que, titulo: titulo.into(), veces: 1, ultima: f }),
        }
        if self.lista.len() > MAXIMO {
            self.lista.sort_by_key(|e| std::cmp::Reverse(e.ultima));
            self.lista.truncate(MAXIMO * 9 / 10);
        }
        self.pendiente = true;
    }

    #[cfg(any(windows, test))]
    pub fn poner_icono(&mut self, url: &str, icono: &str) {
        let h = sitio(url);
        if url.starts_with("http") && icono.starts_with("http") && icono.len() < 2000 && self.iconos.get(h).is_none_or(|i| i != icono) {
            self.iconos.insert(h.into(), icono.into());
            self.pendiente = true;
        }
    }

    pub fn icono(&self, url: &str) -> &str {
        self.iconos.get(sitio(url)).map_or("", |i| i)
    }

    pub fn olvidar(&mut self, busqueda: bool, que: &str) {
        self.lista.retain(|e| !(e.busqueda == busqueda && e.que == que));
        self.pendiente = true;
    }
    pub fn borrar(&mut self) {
        self.lista.clear();
        self.pendiente = true;
    }
    pub fn poner_similares(&mut self, si: bool) {
        self.similares = si;
        self.pendiente = true;
    }

    fn json(e: &Entrada) -> Value {
        json!({"b": e.busqueda, "q": e.que, "t": e.titulo, "c": if e.busqueda { &e.que } else { corta(&e.que) }})
    }
    fn mejores<'a>(l: impl Iterator<Item = &'a Entrada>, puntos: impl Fn(&Entrada) -> f64, n: usize) -> Vec<Value> {
        let mut l: Vec<_> = l.map(|e| (puntos(e), e)).collect();
        l.sort_by(|a, b| b.0.total_cmp(&a.0));
        l.into_iter().take(n).map(|(_, e)| Self::json(e)).collect()
    }

    /// Coincidencias para lo escrito: páginas primero y después búsquedas. Sin texto, lo último buscado.
    pub fn sugerir(&self, texto: &str) -> Vec<Value> {
        let t = simple(texto.trim());
        if t.is_empty() {
            return Self::mejores(self.lista.iter().filter(|e| e.busqueda), |e| e.ultima as f64, 7);
        }
        let (palabras, ahora): (Vec<_>, _) = (t.split_whitespace().collect(), Self::ahora());
        let sirve = |e: &&Entrada| {
            let todo = simple(&format!("{} {}", if e.busqueda { &e.que } else { corta(&e.que) }, e.titulo));
            palabras.iter().all(|p| todo.contains(p))
        };
        let puntos = |e: &Entrada| {
            let c = simple(if e.busqueda { &e.que } else { corta(&e.que) });
            let inicio = if c.starts_with(&t) { 6.0 } else if simple(&e.titulo).starts_with(&t) { 3.0 } else { 0.0 };
            // La portada de un sitio antes que sus páginas internas.
            let portada = if !e.busqueda && c.trim_end_matches('/').split('/').count() == 1 { 1.5 } else { 0.0 };
            let dias = ahora.saturating_sub(e.ultima) as f64 / 86400.0;
            inicio + portada + (e.veces as f64).ln_1p() + 2.0 / (1.0 + dias / 7.0)
        };
        let mut r = Self::mejores(self.lista.iter().filter(|e| !e.busqueda).filter(sirve), puntos, 4);
        r.extend(Self::mejores(self.lista.iter().filter(|e| e.busqueda).filter(sirve), puntos, 3));
        r
    }

    /// Lo que muestra la pantalla inicial.
    pub fn resumen(&self) -> Value {
        // Un sitio por cuadro: se suman sus páginas y se entra por la más visitada.
        let mut sitios: Vec<(&str, u64, &Entrada)> = vec![];
        for e in self.lista.iter().filter(|e| !e.busqueda) {
            let host = sitio(&e.que);
            match sitios.iter_mut().find(|s| s.0 == host) {
                Some(s) => {
                    s.1 += e.veces;
                    let mejor = |x: &Entrada| (x.veces, std::cmp::Reverse(x.que.len()));
                    if mejor(e) > mejor(s.2) {
                        s.2 = e;
                    }
                }
                None => sitios.push((host, e.veces, e)),
            }
        }
        sitios.sort_by_key(|s| std::cmp::Reverse(s.1));
        let sitios: Vec<_> = sitios.iter().take(24).map(|(h, _, e)| json!({"host": h, "q": e.que, "t": e.titulo, "i": self.iconos.get(*h)})).collect();
        let reciente = |b: bool, n| Self::mejores(self.lista.iter().filter(|e| e.busqueda == b), |e| e.ultima as f64, n);
        let mut paginas = reciente(false, 24);
        for p in &mut paginas {
            p["i"] = json!(self.iconos.get(sitio(p["q"].as_str().unwrap_or(""))));
        }
        json!({"sitios": sitios, "busquedas": reciente(true, 8), "paginas": paginas, "similares": self.similares})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anota_sugiere_y_guarda() {
        let ruta = std::env::temp_dir().join(format!("oxido-historial-{}.json", std::process::id()));
        let _ = fs::remove_file(&ruta);
        let mut h = Historial::abrir(ruta.clone());
        let ver = |v: Vec<Value>| v.iter().map(|e| e["q"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        h.visitar("https://www.youtube.com/watch?v=1", "Camión rojo", true);
        for _ in 0..3 {
            h.visitar("https://www.youtube.com/#x", "YouTube", true);
        }
        h.visitar("https://www.youtube.com/", "(1) YouTube", false);
        h.visitar("https://www.google.com/search?q=camiones+de+juguete&sca=1", "camiones - Google", true);
        h.visitar("oxido://localhost/inicio", "x", true);
        assert_eq!(h.lista.len(), 3);
        assert_eq!((h.lista[1].veces, h.lista[1].titulo.as_str()), (3, "(1) YouTube"));
        assert_eq!(ver(h.sugerir("you")), ["https://www.youtube.com/", "https://www.youtube.com/watch?v=1"]);
        assert_eq!(ver(h.sugerir("CAMION")), ["https://www.youtube.com/watch?v=1", "camiones de juguete"]);
        assert_eq!(ver(h.sugerir("")), ["camiones de juguete"]);
        h.poner_icono("https://www.youtube.com/watch?v=1", "https://www.youtube.com/f.ico");
        h.poner_icono("https://otro.cl/", "https://otro.cl/f.ico");
        h.poner_icono("https://www.youtube.com/", "javascript:1");
        assert_eq!(h.resumen()["sitios"], json!([{"host": "youtube.com", "q": "https://www.youtube.com/", "t": "(1) YouTube", "i": "https://www.youtube.com/f.ico"}]));

        h.poner_similares(false);
        h.guardar().unwrap();
        let mut otro = Historial::abrir(ruta.clone());
        assert_eq!((&otro.lista, otro.similares), (&h.lista, false));
        assert_eq!(otro.iconos.keys().collect::<Vec<_>>(), ["youtube.com"]);
        otro.olvidar(true, "camiones de juguete");
        assert_eq!(otro.sugerir("").len(), 0);
        otro.borrar();
        otro.guardar().unwrap();
        assert_eq!(Historial::abrir(ruta.clone()).lista.len(), 0);
        fs::remove_file(&ruta).unwrap();
    }

    #[test]
    fn no_crece_sin_fin() {
        let mut h = Historial::abrir("/no/existe".into());
        for i in 0..MAXIMO + 50 {
            h.visitar(&format!("https://a.cl/{i}"), "", true);
        }
        assert!(h.lista.len() <= MAXIMO);
    }
}
