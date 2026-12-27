// shortcut: no funciona con el foco dentro de un iframe; pasar a AcceleratorKeyPressed de WebView2 si molesta.
addEventListener('keydown', e => {
  if (!e.isTrusted || e.altKey) return;
  const k = e.key.toLowerCase();
  const o = e.key === 'F5' ? 'recargar'
    : !(e.ctrlKey || e.metaKey) ? null
    : k === 'tab' ? (e.shiftKey ? 'anterior' : 'siguiente')
    : e.shiftKey ? (k === 't' ? 'reabrir' : null)
    : { t: 'nueva', w: 'cerrar', l: 'direccion', r: 'recargar', j: 'descargas' }[k];
  if (!o) return;
  e.preventDefault();
  e.stopImmediatePropagation();
  window.ipc.postMessage(o);
}, true);
