/// Convierte lo escrito en la barra en una URL: dirección si lo parece, búsqueda si no.
pub fn resolver(texto: &str) -> String {
    let t = texto.trim();
    let minus = t.to_ascii_lowercase();
    if ["http://", "https://", "file://"].iter().any(|p| minus.starts_with(p)) || minus == "about:blank" {
        return t.into();
    }
    if !t.contains(char::is_whitespace) && !t.contains('@') {
        let host = minus.split(['/', '?', '#', ':']).next().unwrap_or("");
        let es_ip = host.parse::<std::net::Ipv4Addr>().is_ok();
        if host == "localhost" || es_ip {
            return format!("http://{t}");
        }
        let fin_valido = host.rsplit_once('.').is_some_and(|(antes, fin)| {
            !antes.is_empty() && fin.len() >= 2 && fin.chars().all(char::is_alphabetic)
        });
        if fin_valido || (host.contains('.') && host.contains("xn--")) {
            return format!("https://{t}");
        }
    }
    buscar(t)
}

pub fn buscar(texto: &str) -> String {
    format!("https://www.google.com/search?q={}", codificar(texto.trim()))
}

/// Lo contrario de `buscar`: el texto, si la dirección es una búsqueda de Google.
pub fn texto_buscado(url: &str) -> Option<String> {
    let (host, resto) = url.split_once("://")?.1.split_once('/')?;
    let consulta = resto.strip_prefix("search?")?;
    if !host.strip_prefix("www.").unwrap_or(host).starts_with("google.") {
        return None;
    }
    let q = consulta.split(['&', '#']).find_map(|p| p.strip_prefix("q="))?.replace('+', " ");
    let (b, mut r, mut i) = (q.as_bytes(), vec![], 0);
    while i < b.len() {
        let hex = b.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        match hex.filter(|_| b[i] == b'%') {
            Some(h) => {
                r.push(h);
                i += 3;
            }
            None => {
                r.push(b[i]);
                i += 1;
            }
        }
    }
    let t = String::from_utf8_lossy(&r).trim().to_string();
    (!t.is_empty()).then_some(t)
}

/// Id de la extensión si la dirección es su página en la Chrome Web Store.
pub fn extension_de_tienda(url: &str) -> Option<&str> {
    let resto = url.strip_prefix("https://chromewebstore.google.com/")?.split(['?', '#']).next()?;
    let mut partes = resto.split('/').skip_while(|p| *p != "detail").skip(1);
    partes.find(|p| p.len() == 32 && p.bytes().all(|b| (b'a'..=b'p').contains(&b)))
}

/// Lo que llega al abrir el programa: un archivo del disco (.html) o lo mismo que en la barra.
pub fn desde_argumento(arg: &str) -> String {
    match std::path::absolute(arg) {
        Ok(ruta) if ruta.is_file() => url_de_archivo(&ruta.to_string_lossy()),
        _ => resolver(arg),
    }
}

fn url_de_archivo(ruta: &str) -> String {
    let ruta = if cfg!(windows) { ruta.replace('\\', "/") } else { ruta.into() };
    let partes: Vec<_> = ruta.split('/').map(|p| codificar(p).replace('+', "%20").replace("%3A", ":")).collect();
    let ruta = partes.join("/");
    // Una ruta de red (//equipo/carpeta) ya trae su host.
    if ruta.starts_with("//") { format!("file:{ruta}") } else { format!("file:///{}", ruta.trim_start_matches('/')) }
}

pub fn codificar(t: &str) -> String {
    t.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{buscar, extension_de_tienda, resolver, texto_buscado, url_de_archivo};

    #[test]
    fn busquedas_de_ida_y_vuelta() {
        for t in ["gatos con sueño", "50% + iva & más", "%zz", "日本"] {
            assert_eq!(texto_buscado(&buscar(t)).as_deref(), Some(t));
        }
        assert_eq!(texto_buscado("https://www.google.cl/search?hl=es&q=a+b&x=1").as_deref(), Some("a b"));
        for u in ["https://www.google.com/maps?q=a", "https://malo.cl/search?q=a", "https://www.google.com/search?q="] {
            assert_eq!(texto_buscado(u), None);
        }
    }

    #[test]
    fn tienda() {
        let id = "ddkjiahejlhfcafbddmgiahcphecmpfh";
        for u in [format!("ublock-origin-lite/{id}"), format!("{id}?hl=es"), format!("x/{id}/reviews")] {
            assert_eq!(extension_de_tienda(&format!("https://chromewebstore.google.com/detail/{u}")), Some(id));
        }
        for u in ["https://chromewebstore.google.com/", "https://chromewebstore.google.com/detail/x/corto"] {
            assert_eq!(extension_de_tienda(u), None);
        }
        assert_eq!(extension_de_tienda(&format!("https://chromewebstore.google.com.malo.cl/detail/x/{id}")), None);
    }

    #[test]
    fn archivos() {
        assert_eq!(url_de_archivo("/a b/ñ#1+.html"), "file:///a%20b/%C3%B1%231%2B.html");
        assert_eq!(url_de_archivo("C:/x/y.html"), "file:///C:/x/y.html");
        assert_eq!(url_de_archivo("//pc/x.html"), "file://pc/x.html");
    }

    #[test]
    fn direcciones_y_busquedas() {
        for (entrada, salida) in [
            ("youtube.com", "https://youtube.com"),
            (" github.com/a?b=c ", "https://github.com/a?b=c"),
            ("https://a.cl", "https://a.cl"),
            ("localhost:3000/x", "http://localhost:3000/x"),
            ("192.168.1.1", "http://192.168.1.1"),
            ("gatos con sueño", "https://www.google.com/search?q=gatos+con+sue%C3%B1o"),
            ("3.14", "https://www.google.com/search?q=3.14"),
            ("a&b", "https://www.google.com/search?q=a%26b"),
            ("yo@correo.cl", "https://www.google.com/search?q=yo%40correo.cl"),
            ("javascript:alert(1)", "https://www.google.com/search?q=javascript%3Aalert%281%29"),
        ] {
            assert_eq!(resolver(entrada), salida);
        }
    }
}
