// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

(() => {
  if (window.__h) return 'ok';
  const W = __webpack_modules__, cache = {};
  function req(id) {
    if (cache[id]) return cache[id].exports;
    const m = cache[id] = { exports: {} };
    W[id].call(m.exports, m, m.exports, req);
    return m.exports;
  }
  req.d = (e, t) => { for (const k in t) if (!Object.prototype.hasOwnProperty.call(e, k)) Object.defineProperty(e, k, { enumerable: true, get: t[k] }); };
  req.r = e => { Object.defineProperty(e, '__esModule', { value: true }); };
  req.n = e => { const g = e && e.__esModule ? () => e.default : () => e; req.d(g, { a: g }); return g; };
  req.o = (o, p) => Object.prototype.hasOwnProperty.call(o, p);
  req.g = globalThis;
  const src = {};
  const text = k => (src[k] ??= String(W[k]));
  const find = needle => Object.keys(W).find(k => text(k).includes(needle));

  const miss = m => Object.assign(new Error(m), { miss: true });
  let transport = null;
  const clients = Object.create(null);
  function client(service) {
    if (clients[service]) return clients[service];
    if (!transport) {
      const t = req(find('return new c(e.executeEsperantoCall'));
      transport = t.n1();
    }
    const id = find('static SERVICE_ID="' + service + '"');
    if (!id) throw miss('нет сервиса ' + service);
    const C = Object.values(req(id)).find(v => typeof v === 'function' && v.SERVICE_ID === service);
    if (!C) throw miss('нет сервиса ' + service);
    return (clients[service] = new C(transport));
  }
  function plain(v, depth = 0) {
    if (depth > 40 || v === null || v === undefined) return v ?? null;
    if (v instanceof Uint8Array) return '';
    if (Array.isArray(v)) return v.map(x => plain(x, depth + 1));
    if (v instanceof Map) return Object.fromEntries([...v].map(([k, x]) => [k, plain(x, depth + 1)]));
    if (typeof v === 'object') {
      if (typeof v.toNumber === 'function' && 'low' in v) return v.toNumber();
      const o = {};
      for (const k of Object.keys(v)) o[k] = plain(v[k], depth + 1);
      return o;
    }
    if (typeof v === 'bigint') return Number(v);
    return v;
  }
  function call(service, method, partial) {
    const c = client(service);
    return c[method](partial).then(r => JSON.stringify(plain(r)));
  }
  function shape(service, method) {
    const c = client(service);
    const M = c.constructor.METHODS[method];
    return JSON.stringify(plain(M.requestType.fromPartial({})));
  }
  async function hashes() {
    const out = {};
    const re = /"([a-zA-Z0-9]+)","(?:query|mutation)","([0-9a-f]{64})"/g;
    for (const k of Object.keys(W)) for (const m of text(k).matchAll(re)) out[m[1]] = m[2];
    const files = ['xpui-routes-artist.js', 'xpui-routes-search.js', 'xpui-routes-album.js', 'xpui-routes-playlist.js', 'xpui-routes-track-v2.js'];
    for (const f of files) {
      try {
        const t = await (await fetch('/' + f)).text();
        for (const m of t.matchAll(re)) out[m[1]] ??= m[2];
      } catch (e) {}
    }
    return JSON.stringify(out);
  }
  function rawToken() {
    return new Promise(ok => {
      const enc = new TextEncoder();
      const parts = [enc.encode('spotify.authentication.login5.impl.proto.AccessTokenClient'), enc.encode('getToken'), new Uint8Array(0)];
      const buf = new Uint8Array(parts.reduce((a, p) => a + 4 + p.length, 0));
      const dv = new DataView(buf.buffer);
      let o = 0;
      for (const p of parts) { dv.setInt32(o, p.length); o += 4; buf.set(p, o); o += p.length; }
      executeEsperantoCall({ request: buf.buffer, persistent: false,
        onSuccess: r => { const t = new TextDecoder().decode(new Uint8Array(r)); const m = t.match(/[A-Za-z0-9_-]{100,}/); ok(m ? m[0] : ''); },
        onFailure: () => ok('') });
      setTimeout(() => ok(''), 6000);
    });
  }
  const PL = 'spotify.playlist_esperanto.proto.PlaylistService', PD = 'spotify.playlist_esperanto.proto.PlaylistDataService';
  const COLL = 'spotify.collection_platform_esperanto.proto.CollectionPlatformService';
  const mixed = {};
  const MIX_POLICY = { formatListAttributes: true, userCapabilities: true, containsSpotifyTracks: true, ownedBySelf: true };
  function mixOf(uri, d, prod) {
    const attrs = d.playlist?.playlistMetadata?.formatListAttributes || [];
    const attr = k => (Array.isArray(attrs) ? attrs.find(a => a.key === k)?.value : attrs?.[k]);
    const on = attr('mix') === 'true' || attr('mix-type') === 'only-auto';
    const u = d.userCapabilities || {};
    const can = !!u.canMixPlaylist && !!d.containsSpotifyTracks && pick(prod?.pairs, 'mixing-tools') === 'EDIT';
    mixed[uri] = on;
    return { can, on };
  }
  async function mixInfo(uri) {
    const [r, prod] = await Promise.all([
      client(PD).get({ uri, query: { range: { start: 0, length: 0 } }, policy: { playlist: MIX_POLICY } }),
      soft(client('spotify.product_state.esperanto.proto.ProductState').getValues({})),
    ]);
    return JSON.stringify({ uri, ...mixOf(uri, r?.data || {}, prod) });
  }
  const NO_DATES = ['daily-mix', 'my-mix', 'car-mix', 'personalized-podcasts', 'daylist', 'inspiredby-mix'];
  const AUDIO_ATTRS = 222;
  const ATTRS_POLICY = { link: true, extension: [AUDIO_ATTRS] };
  const canViewMix = prod => ['VIEW', 'LISTEN', 'EDIT'].includes(pick(prod?.pairs, 'mixing-tools'));
  const hexOf = b => (b ? Array.from(b instanceof Uint8Array ? b : new Uint8Array(b.buffer || b), x => x.toString(16).padStart(2, '0')).join('') : '');
  const attrsOf = it => hexOf([...(it.trackMetadata?.extension || []), ...(it.extension || [])].find(e => e.extensionKind === AUDIO_ATTRS)?.data);
  const attrsGet = (uri, n) => client(PD).get({ uri, query: { boolPredicates: [7], range: { start: 0, length: n } }, policy: { track: { track: ATTRS_POLICY }, item: { uri: true } } });
  async function listInfo(uri, n, mix, hint) {
    const prod = mix ? await soft(client(PSTATE).getValues({})) : null;
    const ext = mix && canViewMix(prod) && (!!hint || mixed[uri] === true);
    const ignored = mix ? soft(client(COLL).contains({ set: 4, items: [uri] })) : null;
    const r = await client(PD).get({ uri, query: { boolPredicates: [7], range: { start: 0, length: n } }, policy: {
      playlist: { ...(mix ? MIX_POLICY : {}), formatListAttributes: true, formatListType: true, collaboratingUsers: { count: true } },
      track: { addTime: true, addedBy: { link: true, username: true, name: true, image: true, thumbnail: true }, ...(ext ? { track: ATTRS_POLICY } : {}) },
      item: { uri: true, addTime: true },
    } });
    const d = r?.data || {};
    const type = d.playlist?.playlistMetadata?.formatListType || d.playlist?.formatListType || '';
    const items = (d.item || []).map(it => {
      const b = it.addedBy || {};
      return [it.uri || '', num(it.addTime) || 0, b.link || '', b.displayName || b.name || b.username || '', b.thumbnailUri || b.smallLink || b.imageUri || b.standardLink || '', ext ? attrsOf(it) : ''];
    });
    const out = { uri, collab: num(d.collaborators?.count) || 0, dates: !NO_DATES.includes(type), items };
    const fa = d.playlist?.playlistMetadata?.formatListAttributes || [];
    const fattr = k => (Array.isArray(fa) ? fa.find(a => a.key === k)?.value : fa?.[k]) || '';
    out.banner = fattr('header_image_url_desktop');
    if (ignored) {
      const c = await ignored;
      if (c) out.ignored = !!c.contains?.found?.[0];
    }
    if (mix) {
      Object.assign(out, mixOf(uri, d, prod), { mix: true });
      if (out.on && canViewMix(prod)) {
        if (!ext) {
          const a = await soft(attrsGet(uri, n));
          (a?.data?.item || []).forEach((it, i) => { if (items[i] && items[i][0] === it.uri) items[i][5] = attrsOf(it); });
        }
        out.attrs = true;
      }
    }
    return JSON.stringify(out);
  }
  async function audioAttrs(uri, n) {
    if (!canViewMix(await soft(client(PSTATE).getValues({})))) return JSON.stringify({ uri, items: [] });
    const r = await attrsGet(uri, n);
    return JSON.stringify({ uri, items: (r?.data?.item || []).map(it => [it.uri || '', attrsOf(it)]) });
  }
  async function setMix(uri, on) {
    const lens = new Uint8Array([0x0a, 3, 0x6d, 0x69, 0x78]);
    await client(PL).emitSignals({ listUri: uri, lenses: on ? ['mix'] : [], signals: [{ identifier: 'mix-state', clientPayload: on ? new Uint8Array([8, 1]) : new Uint8Array(0), signalData: lens, force: !!on }] });
    if (!on) await client(PL).requestLenses({ uri, lenses: [{ identifier: 'mix', active: false, removeByPrefix: false }] });
    return mixInfo(uri);
  }
  async function playlistItems(uri, start) {
    const get = (showUnavailable, start, length, policy) =>
      client(PD).get({ uri, query: { boolPredicates: [7], showUnavailable, range: { start, length } }, policy });
    const PAGE = 2000;
    const first = !start;
    const page = get(false, start || 0, PAGE, {
      track: { track: { link: true, name: true }, album: { album: { link: true, name: true } }, artist: { link: true, name: true } },
      episode: { episode: { link: true, name: true }, show: { link: true, name: true } },
    });
    const [r, all] = await Promise.all([page, first ? get(true, 0, 0, { playlist: { unrangedLength: true } }) : null]);
    const d = r?.data;
    if (!d || !Array.isArray(d.item)) throw new Error('нет списка');
    const items = d.item.map(i => {
      const t = i.trackMetadata, e = i.episodeMetadata;
      if (t?.link) return { uri: t.link, name: t.name || '', artists: (t.artist || []).map(a => ({ name: a.name || '', uri: a.link || '' })), album: t.album?.name || '' };
      if (e?.link) return { uri: e.link, name: e.name || '', artists: e.show?.name ? [{ name: e.show.name, uri: e.show.link || '' }] : [], album: e.show?.name || '' };
      return { uri: i.uri || '', name: '', artists: [], album: '' };
    });
    return JSON.stringify({ total: Math.max(num(all?.data?.unrangedLength) ?? 0, items.length), items, full: items.length === PAGE });
  }
  async function play(ctx, trackUri, feature, shuffle) {
    if (ctx.startsWith('spotify:playlist:') && !(ctx in mixed)) await Promise.race([soft(mixInfo(ctx)), new Promise(r => setTimeout(r, 1000))]);
    if (ctx in mixed) {
      await soft(client(PL).requestLenses({ uri: ctx, lenses: [{ identifier: 'mix', active: mixed[ctx], removeByPrefix: false }] }));
    }
    const p = { context: { uri: ctx, url: 'context://' + ctx }, playOrigin: { featureIdentifier: feature || 'hyperion' } };
    if (trackUri) p.options = { skipTo: { trackUri } };
    if (shuffle) p.options = { ...(p.options || {}), playerOptionsOverride: { shufflingContext: { value: true } } };
    return client('spotify.player.esperanto.proto.ContextPlayer').play({ preparePlayRequest: p }).then(r => JSON.stringify(plain(r)));
  }
  async function queueAdd(uris) {
    const cp = client('spotify.player.esperanto.proto.ContextPlayer');
    if (uris.length === 1) {
      await cp.addToQueue({ track: { uri: uris[0] } });
      return JSON.stringify({ n: 1 });
    }
    const q = await new Promise((ok, bad) => {
      let sub = null, done = false;
      const fin = (v, e) => { if (done) return; done = true; try { sub && sub.cancel(); } catch (x) {} e ? bad(e) : ok(v); };
      try {
        sub = cp.getQueue({}, r => fin(r));
        if (done) sub.cancel();
      } catch (e) {
        fin(null, e);
      }
      setTimeout(() => fin(null, new Error('очередь не пришла')), 5000);
    });
    const next = [...(q.nextTracks || [])];
    const at = next.map(e => e.provider).lastIndexOf('queue');
    next.splice(at + 1, 0, ...uris.map(uri => ({ contextTrack: { uri, metadata: { is_queued: 'true' } }, provider: 'queue' })));
    await cp.setQueue({ nextTracks: next, prevTracks: q.prevTracks || [], queueRevision: BigInt(String(q.queueRevision ?? 0)) });
    return JSON.stringify({ n: uris.length });
  }
  async function ignoreRecs(uri, on) {
    await client(COLL)[on ? 'add' : 'remove']({ set: 4, items: [uri] });
    const c = await soft(client(COLL).contains({ set: 4, items: [uri] }));
    return JSON.stringify({ ignored: c ? !!c.contains?.found?.[0] : on });
  }
  async function playPages(ctx, uris, index, feature) {
    const p = {
      context: { uri: ctx, pages: [{ tracks: uris.map(uri => ({ uid: '', uri, metadata: {} })), isLoading: false }], isLoading: false },
      playOrigin: { featureIdentifier: feature || 'hyperion' },
      options: { skipTo: { trackUri: uris[index] || '', trackIndex: { value: BigInt(index) } } },
    };
    return client('spotify.player.esperanto.proto.ContextPlayer').play({ preparePlayRequest: p }).then(r => JSON.stringify(plain(r)));
  }
  const PREFS = 'spotify.prefs.esperanto.proto.Prefs', PSTATE = 'spotify.product_state.esperanto.proto.ProductState',
    PSET = 'spotify.playback_settings.esperanto.proto.PlaybackSettings', SCROBBLE = 'spotify.scrobble.esperanto.proto.Scrobble';
  const pick = (m, k) => (m instanceof Map ? m.get(k) : m?.[k]);
  const num = v => (v == null ? null : typeof v === 'bigint' ? Number(v) : typeof v.toNumber === 'function' ? v.toNumber() : Number(v));
  const soft = p => p.catch(e => { console.warn('hyperion settings', e); return null; });
  async function settings() {
    const [prefs, prod, user, priv] = await Promise.all([
      soft(client(PREFS).getAll({})),
      soft(client(PSTATE).getValues({})),
      soft(client(PSET).getSettings({ requestedSettingFields: [9, 10, 11], includeUserSettings: true, contentIds: [] })),
      soft(client(SCROBBLE).getIncognitoMode({})),
    ]);
    const e = prefs?.entries, p = prod?.pairs, u = user?.userSettings || {};
    const n = (k, d) => num(pick(e, k)?.number) ?? d;
    const b = (k, d) => pick(e, k)?.bool ?? d;
    const s = k => pick(p, k);
    return JSON.stringify({
      quality: n('audio.play_bitrate_non_metered_enumeration', 0),
      download: n('audio.sync_bitrate_enumeration', 3),
      downgrade: b('audio.allow_downgrade', true),
      normalize: b('audio.normalize_v2', true),
      loudness: n('audio.loudness.environment', 1),
      mono: b('audio.downmixer_v2', false),
      automix: b('audio.automix', true),
      crossfade: !!u.crossfade,
      crossfadeMs: num(u.crossfadeDurationMs) ?? 5000,
      gapless: u.gapless ?? true,
      autoplay: s('autoplay') !== '0',
      explicit: s('filter-explicit-content') !== '1',
      explicitLocked: s('lock-filter-explicit-content') === '1',
      max: num(s('audio-quality')) ?? 0,
      privateSession: !!priv?.incognitoMode,
    });
  }
  async function setSetting(key, v) {
    const pref = (k, val) => client(PREFS).set({ entries: { [k]: val } });
    const user = (id, value) => client(PSET).setSettings({ userSettings: [{ id, value }], contentSettings: [] });
    const put = pairs => client(PSTATE).putValuesSync({ pairs });
    switch (key) {
      case 'quality':
        await pref('audio.play_bitrate_non_metered_enumeration', { number: BigInt(v) });
        await pref('audio.play_bitrate_enumeration', { number: BigInt(v) });
        break;
      case 'download': await pref('audio.sync_bitrate_enumeration', { number: BigInt(v) }); break;
      case 'downgrade': await pref('audio.allow_downgrade', { bool: !!v }); break;
      case 'normalize': await pref('audio.normalize_v2', { bool: !!v }); break;
      case 'loudness': await pref('audio.loudness.environment', { number: BigInt(v) }); break;
      case 'mono': await pref('audio.downmixer_v2', { bool: !!v }); break;
      case 'automix': await pref('audio.automix', { bool: !!v }); break;
      case 'crossfade': await user(10, { boolValue: !!v }); break;
      case 'crossfade-sec': await user(11, { intValue: v * 1000 }); break;
      case 'gapless': await user(9, { boolValue: !!v }); break;
      case 'autoplay': await put({ autoplay: v ? '1' : '0' }); break;
      case 'explicit': await put({ 'filter-explicit-content': v ? '0' : '1' }); break;
      case 'private': await client(SCROBBLE).putIncognitoMode({ incognitoMode: !!v }); break;
      default: throw new Error('нет настройки ' + key);
    }
    return settings();
  }
  const ADDON_MAX = 4 * 1024 * 1024;
  const own = (o, k) => Object.prototype.hasOwnProperty.call(o, k);
  const addonRuns = new Map();
  function addonIn(v) {
    if (Array.isArray(v)) return v.map(addonIn);
    if (v === null || typeof v !== 'object') return v;
    const ks = Object.keys(v);
    if (ks.length === 1 && typeof v[ks[0]] === 'string') {
      if (ks[0] === '$big') return BigInt(v.$big);
      if (ks[0] === '$hex') return Uint8Array.from(v.$hex.match(/../g) || [], x => parseInt(x, 16));
    }
    const o = {};
    for (const k of ks) if (k !== '__proto__') o[k] = addonIn(v[k]);
    return o;
  }
  function addonOut(v, depth = 0) {
    if (depth > 40 || v === null || v === undefined || typeof v === 'function' || typeof v === 'symbol') return null;
    if (typeof v === 'bigint') return Number.isSafeInteger(Number(v)) ? Number(v) : { $big: String(v) };
    if (typeof v !== 'object') return v;
    if (v instanceof Uint8Array) return { $hex: hexOf(v) };
    if (Array.isArray(v)) return v.map(x => addonOut(x, depth + 1));
    if (typeof v.toNumber === 'function' && 'low' in v) return addonOut(BigInt(v.toString()));
    const o = {};
    for (const [k, x] of v instanceof Map ? v : Object.entries(v)) if (k !== '__proto__') o[k] = addonOut(x, depth + 1);
    return o;
  }
  function addonOp(text) {
    if (typeof window.__hpush !== 'function') return 'нет привязки';
    const { op, run, id, service, method, args } = JSON.parse(text);
    const subs = addonRuns.get(run);
    const cancel = s => { try { s.cancel(); } catch (e) {} };
    if (op === 'drop') { if (subs) for (const s of subs.values()) cancel(s); addonRuns.delete(run); return 'ok'; }
    if (op === 'cancel') { if (subs?.has(id)) { cancel(subs.get(id)); subs.delete(id); } return 'ok'; }
    const push = o => { try { window.__hpush(JSON.stringify({ k: 'addon', run, id, ...o })); } catch (e) {} };
    const bad = (e, gone) => push({ ok: false, v: String(e?.message || e), miss: gone === true || undefined });
    const data = r => { const v = JSON.stringify(addonOut(r)); if (v.length > ADDON_MAX) throw new Error('слишком большой ответ'); return v; };
    try {
      if (!/^[\w.]+$/.test(service)) throw new Error('имя службы');
      const c = client(service), M = c.constructor.METHODS;
      if (!own(M, method) || typeof c[method] !== 'function') throw miss('нет метода ' + method);
      if (!!M[method].isStreaming !== (op === 'sub')) throw new Error(op === 'sub' ? method + ' не подписка' : method + ' это подписка');
      if (op === 'sub') {
        const s = c[method](addonIn(args), r => { try { push({ ev: true, v: data(r) }); } catch (e) {} });
        if (!addonRuns.has(run)) addonRuns.set(run, new Map());
        addonRuns.get(run).set(id, s);
      } else {
        c[method](addonIn(args)).then(r => push({ ok: true, v: data(r) })).catch(e => bad(e));
      }
    } catch (e) {
      bad(e, e?.miss);
    }
    return 'ok';
  }
  const VIDEO = ['music-video-disabled', 'other-video-disabled'];
  async function videoGet() {
    const p = (await client(PSTATE).getValues({})).pairs;
    return JSON.stringify(Object.fromEntries(VIDEO.map(k => [k, pick(p, k) ?? '0'])));
  }
  async function videoSet(json) {
    const want = JSON.parse(json);
    await client(PSTATE).putValuesSync({ pairs: want });
    return videoGet();
  }
  function canvas() {
    return new Promise(ok => {
      let sub = null, done = false;
      const fin = v => { if (done) return; done = true; try { sub && sub.cancel(); } catch (e) {} ok(JSON.stringify(v)); };
      try {
        sub = client('spotify.player.esperanto.proto.ContextPlayer').getState({}, st => {
          const t = st?.track?.contextTrack;
          let m = t?.metadata || {};
          if (m instanceof Map) m = Object.fromEntries(m);
          fin({ uri: t?.uri || '', url: m['canvas.url'] || '', type: m['canvas.type'] || '' });
        });
        if (done) sub.cancel();
      } catch (e) {
        fin({ uri: '', url: '', type: '', error: String(e) });
      }
      setTimeout(() => fin({ uri: '', url: '', type: '' }), 5000);
    });
  }
  let subs = [], likedSub = null;
  function watch() {
    if (typeof window.__hpush !== 'function') return 'нет привязки';
    for (const s of subs) { try { s.cancel(); } catch (e) {} }
    subs = [];
    try { likedSub && likedSub.cancel(); } catch (e) {}
    likedSub = null;
    const push = o => { try { window.__hpush(JSON.stringify(o)); } catch (e) {} };
    const sub = (svc, method, req, cb) => {
      try { subs.push(client(svc)[method](req, cb)); } catch (e) { push({ k: 'error', where: method, e: String(e) }); }
    };
    let last = '', likedUri = '';
    sub('spotify.player.esperanto.proto.ContextPlayer', 'getState', { prevTracksCap: 0, nextTracksCap: 0 }, st => {
      const o = { k: 'player', ctx: st?.contextUri || '', track: st?.track?.contextTrack?.uri || '', paused: !!st?.isPaused };
      if (st?.isBuffering && !o.paused) o.at = Number(st.positionAsOfTimestamp?.value ?? st.positionAsOfTimestamp ?? 0);
      const key = o.ctx + '|' + o.track + '|' + o.paused + '|' + o.at;
      if (key !== last) { last = key; push(o); }
      if (o.track !== likedUri) {
        likedUri = o.track;
        try { likedSub && likedSub.cancel(); } catch (e) {}
        likedSub = null;
        if (o.track.startsWith('spotify:track:')) {
          const uri = o.track;
          try {
            likedSub = client('spotify.collection_esperanto.proto.CollectionService').streamContains({ uri: [uri] }, r => push({ k: 'liked', uri, on: !!r?.found?.[0] }));
          } catch (e) {}
        }
      }
    });
    sub('spotify.playback_esperanto.proto.PlaybackService', 'subVolume', {}, r => push({ k: 'volume', v: r?.volume }));
    let libKey = '';
    const libPrint = m => {
      if (!m || !Array.isArray(m.entity)) return '';
      let h1 = 0, h2 = 0;
      const add = x => {
        const t = String(x ?? '') + '\u0001';
        for (let i = 0; i < t.length; i++) { const c = t.charCodeAt(i); h1 = Math.imul(h1 ^ c, 0x01000193); h2 = Math.imul(h2 + c, 0x5bd1e995) ^ (h2 >>> 15); }
      };
      for (const e of [...(m.pinnedEntity || []), ...m.entity]) {
        const i = e?.entityInfo || {}, off = Number(i.offlineAvailability ?? 0);
        [i.uri, i.name, i.imageUri, !!i.pinned, off >= 2 && off <= 4, i.addTime, e?.playlist?.creatorName, !!e?.playlist?.ownedBySelf, e?.album?.artistName].forEach(add);
      }
      return h1 + ':' + h2 + ':' + m.entity.length;
    };
    sub(YOUR_LIBRARY_SVC, 'streamAll', { updateThrottling: 1000, header: { length: 2000, separatePinnedItems: true, totalCount: true, sortOrder: { sortOrder: 6 } } }, m => {
      const key = libPrint(m), same = key !== '' && key === libKey;
      libKey = key;
      if (!same) push({ k: 'library' });
    });
    return 'ok';
  }
  const YOUR_LIBRARY_SVC = 'spotify.your_library_esperanto.proto.YourLibraryService';
  window.__h = { call, shape, hashes, rawToken, play, playPages, queueAdd, ignoreRecs, client, settings, setSetting, mixInfo, listInfo, audioAttrs, setMix, playlistItems, videoGet, videoSet, canvas, watch, addonOp };
  if (typeof window.__hpush === 'function') watch();
  return 'ok';
})()
