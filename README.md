# Óxido

Navegador de escritorio escrito en Rust. En Windows usa el motor WebView2 (Chromium) que ya trae el sistema.

## Usar
Abre `Instalar Oxido.exe`. Se quita desde Configuración > Aplicaciones.
Los datos (sesiones, favoritos) se guardan en `%LOCALAPPDATA%\Oxido`.

## Segundo plano
Al cerrar la ventana, Óxido sigue abierto y lo que suena continúa. Un clic en su icono junto al reloj la vuelve a abrir; clic derecho > Salir de Óxido lo cierra del todo. Cerrar la última pestaña también lo cierra.

## Memoria
Las pestañas sin uso apagan su motor (salvo que `src/ocupada.js` vea una llamada, algo escrito o una subida), y con la ventana escondida y todo apagado se cierra también la barra. Cotorra y Recado comparten el motor con Óxido: por eso las opciones de `src/ventana.rs` tienen que ser idénticas en los tres.

## Atajos
| Tecla | Acción |
|---|---|
| Ctrl+T / Ctrl+W | Nueva / cerrar pestaña |
| Ctrl+Shift+T | Reabrir la última cerrada |
| Ctrl+Tab / Ctrl+Shift+Tab | Pestaña siguiente / anterior |
| Ctrl+L | Ir a la barra |
| Ctrl+R o F5 | Recargar |
| Ctrl+J | Descargas |
| Ctrl+D | Guardar en favoritos |
| Ctrl+1 a Ctrl+9 | Ir a una pestaña (9: la última) |
| Clic con la rueda en una pestaña | Cerrarla |

## Compilar
Instala Rust 1.92 o posterior (rustup.rs) y ejecuta `cargo build --release`. Pruebas: `cargo test`.

Instalador (requiere NSIS), desde `instalador/`: `makensis -DVERSION=<versión> -DORIGEN=<carpeta con oxido.exe y WebView2Loader.dll> oxido.nsi`

## Código
- `src/main.rs`: ventana, pestañas y órdenes
- `src/direccion.rs`: decide si lo escrito es dirección o búsqueda
- `src/barra.html`, `src/inicio.html`, `src/atajos.js`: interfaz

## Publicar una versión
1. Subir `version` en `Cargo.toml`.
2. Ejecutar `bash instalador/compilar-en-linux.sh`, que deja el instalador y `version.txt` en `publicado/`.
3. Subir todo junto a `main`. Óxido revisa `version.txt` al abrirse y cada 10 minutos.

## Ajustes
`src/ajustes.rs` guarda lo elegido en `ajustes.json`; la página es `src/ajustes.html`. Las pestañas abiertas quedan en `sesion.json`.
"No preguntar si conservo los programas que bajo" apaga SmartScreen en todas las vistas, porque WebView2 no permite apagar solo la pregunta de las descargas. Viene desactivado.

## Extensiones
Acepta extensiones de Chrome (Manifest V3) desde la Chrome Web Store, una carpeta, un `.zip` o un `.crx`. El código está en `src/extensiones.rs` y su página en `src/extensiones.html`. Se guardan en `%LOCALAPPDATA%\Oxido\extensiones`.

## Historial y sugerencias
`src/historial.rs` guarda búsquedas y páginas en `%LOCALAPPDATA%\Oxido\historial.json`, solo en el PC. Mientras se escribe, el texto se manda a Google para pedir búsquedas parecidas; se apaga en Personalizar, en la pantalla inicial. El fondo, la foto y los sitios agregados quedan en el almacenamiento local de esa página. Las direcciones no se mandan.
