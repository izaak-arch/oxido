// En Windows las páginas usan antes motor::atajos (main.rs), que tiene la misma lista; esto queda para la barra.
addEventListener('keydown', e => {
  if (!e.isTrusted || e.altKey) return;
  const k = e.key.toLowerCase();
  const o = e.key === 'F5' ? 'recargar'
    : !(e.ctrlKey || e.metaKey) ? null
    : k === 'tab' ? (e.shiftKey ? 'anterior' : 'siguiente')
    : e.shiftKey ? (k === 't' ? 'reabrir' : null)
    : /^[1-9]$/.test(k) ? 'pestana' + k
    : { t: 'nueva', w: 'cerrar', l: 'direccion', r: 'recargar', j: 'descargas', d: 'favorito' }[k];
  if (!o) return;
  e.preventDefault();
  e.stopImmediatePropagation();
  window.ipc.postMessage(o);
}, true);
