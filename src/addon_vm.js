// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

(host => {
  'use strict';
  const { parse, stringify } = JSON;
  const P = Promise, U8 = Uint8Array;

  const no = function Function() { throw new TypeError('выполнение кода из строк запрещено'); };
  no.prototype = Function.prototype;
  for (const f of [function () {}, async function () {}, function* () {}, async function* () {}]) {
    Object.defineProperty(Object.getPrototypeOf(f), 'constructor', { value: no, writable: false, configurable: false });
  }
  Object.defineProperty(globalThis, 'Function', { value: no, writable: false, configurable: false });
  delete globalThis.eval;
  Object.defineProperty(Error, 'prepareStackTrace', { value: undefined, writable: false, configurable: false });

  const hex = b => { let s = ''; for (const x of b) s += (x < 16 ? '0' : '') + x.toString(16); return s; };
  const enc = v => stringify(v === undefined ? {} : v, (k, x) => {
    if (typeof x === 'bigint') return { $big: String(x) };
    if (x instanceof U8) return { $hex: hex(x) };
    if (x instanceof Map) return Object.fromEntries(x);
    return x;
  });
  const dec = t => parse(t, (k, x) => {
    if (x && typeof x === 'object') {
      if (typeof x.$big === 'string') return BigInt(x.$big);
      if (typeof x.$hex === 'string') { const b = new U8(x.$hex.length / 2); for (let i = 0; i < b.length; i++) b[i] = parseInt(x.$hex.substr(i * 2, 2), 16); return b; }
    }
    return x;
  });
  const ask = (op, id, a, b) => {
    const r = host(op, id, a, b);
    if (r[0] === '!') throw new Error(r.slice(1));
    return r;
  };
  const whole = s => String(s).toWellFormed();
  const pack = v => stringify(v, (k, x) => (typeof x === 'string' ? whole(x) : x));
  const say = e => String(e?.stack ? (e.message ? e.message + '\n' : '') + e.stack : e?.message || e);

  let seq = 0, def = null;
  const waits = new Map(), subs = new Map(), timers = new Map();
  let parts = new Map(), acts = new Map();
  const menus = new Map();
  const log = (...a) => { host('log', 0, a.map(x => (typeof x === 'string' ? x : x instanceof Error ? say(x) : stringify(x) ?? String(x))).join(' '), ''); };
  const fn = f => { if (typeof f !== 'function') throw new TypeError('нужна функция'); return f; };

  const has = (o, k) => Object.prototype.hasOwnProperty.call(o, k);
  const lang = d => host('lang', 0, d ? 'default' : '', '');
  const dict = l => { const t = l && host('dict', 0, l, ''); return t ? parse(t) : {}; };
  let words = null;
  const langs = new Set();

  const api = {
    get locale() { return lang(false); },
    t(key, sub) {
      words ??= [dict(lang(false)), dict(lang(true))];
      const w = words.find(w => has(w, key));
      const s = w ? w[key] : String(key);
      return sub ? s.replace(/\{(\w+)\}/g, (m, k) => (has(sub, k) ? String(sub[k]) : m)) : s;
    },
    onLocale(f) {
      const e = { f: fn(f) };
      langs.add(e);
      return Object.freeze({ cancel() { langs.delete(e); } });
    },
    addon(d) {
      if (def) throw new Error('hyperion.addon вызван дважды');
      fn(d?.start);
      def = d;
    },
    call(service, method, args) {
      return new P((ok, bad) => {
        const id = ++seq;
        ask('call', id, stringify([String(service), String(method)]), enc(args));
        waits.set(id, [ok, bad]);
      });
    },
    subscribe(service, method, args, f) {
      fn(f);
      const id = ++seq;
      ask('sub', id, stringify([String(service), String(method)]), enc(args));
      subs.set(id, f);
      return Object.freeze({ cancel() { if (subs.delete(id)) host('cancel', id, '', ''); } });
    },
    fetch(url, o) {
      return new P((ok, bad) => {
        const id = ++seq;
        const headers = {};
        for (const [k, v] of Object.entries(o?.headers || {})) headers[k] = String(v);
        ask('fetch', id, pack({ url: String(url), method: String(o?.method || 'GET'), headers, body: o?.body == null ? '' : String(o.body) }), '');
        waits.set(id, [r => ok(Object.freeze({ status: r.status, ok: r.status >= 200 && r.status < 300, url: r.url, headers: Object.freeze(r.headers), text: () => r.body, json: () => parse(r.body) })), bad, true]);
      });
    },
    page(items) {
      const p = new Map(), a = new Map();
      const v = Array.from(items || [], (it, n) => {
        const { onChange, onClick, ...o } = it || {};
        const f = onChange ?? onClick;
        if (f !== undefined) {
          fn(f);
          const key = stringify([o.type, n, o.title]);
          o.cb = parts.get(key) || ++seq;
          p.set(key, o.cb);
          a.set(o.cb, f);
        }
        return o;
      });
      ask('page', 0, pack(v), '');
      parts = p;
      acts = a;
    },
    menu(on, label, f) {
      fn(f);
      const id = ++seq;
      ask('menu', id, pack({ on: typeof on === 'string' ? [on] : on, label: String(label) }), '');
      menus.set(id, f);
      return Object.freeze({ remove() { if (menus.delete(id)) host('unmenu', id, '', ''); } });
    },
    toast(text) { ask('toast', 0, whole(text), ''); },
    storage: Object.freeze({
      get(k) { const r = ask('get', 0, String(k), ''); return r === '' ? undefined : dec(r); },
      set(k, v) { ask('set', 0, String(k), enc(v === undefined ? null : v)); },
      remove(k) { ask('del', 0, String(k), ''); },
      keys() { return parse(ask('keys', 0, '', '')); },
    }),
    log,
  };
  Object.defineProperty(globalThis, 'hyperion', { value: Object.freeze(api), enumerable: true });
  globalThis.console = { log, info: log, warn: log, error: log };

  const timer = every => (f, ms, ...a) => {
    fn(f);
    const id = ++seq;
    ask('timer', id, String(Math.max(0, Number(ms) || 0)), every ? '1' : '');
    timers.set(id, [f, a, every]);
    return id;
  };
  const clear = id => { if (timers.delete(id)) host('untimer', id, '', ''); };
  Object.assign(globalThis, { setTimeout: timer(false), setInterval: timer(true), clearTimeout: clear, clearInterval: clear });

  const result = r => (r === undefined ? '' : typeof r === 'string' ? r : stringify(r) ?? '');
  const run = {
    async start() {
      if (!def) return void host('state', 0, 'failed', 'файл не вызвал hyperion.addon');
      try {
        host('state', 0, 'started', result(await def.start()));
      } catch (e) {
        try { await def.stop?.(); } catch (x) {}
        host('state', 0, 'failed', say(e));
      }
    },
    async stop() {
      try {
        host('state', 0, 'stopped', result(await def?.stop?.()));
      } catch (e) {
        host('state', 0, 'stopped', say(e));
      }
    },
    ok(id, t) { const w = waits.get(id); if (w) { waits.delete(id); w[0](w[2] ? parse(t) : dec(t)); } },
    bad(id, t) { const w = waits.get(id); if (w) { waits.delete(id); w[1](new Error(t)); } else subs.delete(id); },
    locale(id, t) { words = null; for (const e of [...langs]) { try { e.f(t); } catch (x) { log('ошибка: ' + say(x)); } } },
    event(id, t) { subs.get(id)?.(dec(t)); },
    act(id, t) {
      const r = (acts.get(id) || menus.get(id))?.(parse(t));
      if (r instanceof P) r.catch(e => log('ошибка: ' + say(e)));
    },
    timer(id) { const t = timers.get(id); if (!t) return; if (!t[2]) timers.delete(id); t[0](...t[1]); },
  };
  return (kind, id, text) => {
    try { run[kind](id, text); } catch (e) { log('ошибка: ' + say(e)); }
  };
})
