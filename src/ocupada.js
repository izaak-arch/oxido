// Dice si apagar esta página haría perder algo. Va antes que los scripts de la página para poder enterarse.
(() => {
  const llamadas = new Set(), pistas = new Set(), escritos = new Set();
  let avisos = 0;
  const R = window.RTCPeerConnection;
  if (R) window.RTCPeerConnection = new Proxy(R, { construct(t, a, n) { const c = Reflect.construct(t, a, n); llamadas.add(c); return c; } });
  const M = window.MediaDevices?.prototype;
  for (const f of ['getUserMedia', 'getDisplayMedia']) {
    const o = M?.[f];
    if (o) M[f] = function (...a) { const r = o.apply(this, a); r.then(s => s.getTracks().forEach(p => pistas.add(p)), () => {}); return r; };
  }
  // Las páginas con algo a medias (subir un video, un documento sin guardar) avisan antes de cerrarse.
  const A = window.addEventListener, Q = window.removeEventListener;
  window.addEventListener = function (t, ...a) { if (t === 'beforeunload') avisos++; return A.call(this ?? window, t, ...a); };
  window.removeEventListener = function (t, ...a) { if (t === 'beforeunload' && avisos) avisos--; return Q.call(this ?? window, t, ...a); };
  A.call(window, 'input', e => {
    const x = e.composedPath()[0];
    if (e.isTrusted && x?.closest && !x.closest('[type=search],[role=combobox],[role=searchbox],[role=search]')) escritos.add(x);
  }, true);
  Object.defineProperty(window, '__ocupada', { value: conAvisos => {
    for (const c of llamadas) if (c.connectionState === 'closed') llamadas.delete(c);
    for (const p of pistas) if (p.readyState === 'ended') pistas.delete(p);
    for (const x of escritos) if (!x.isConnected || !(x.value ?? x.textContent).trim()) escritos.delete(x);
    return !!(llamadas.size || pistas.size || escritos.size || (conAvisos && (avisos || window.onbeforeunload)));
  } });
})();
