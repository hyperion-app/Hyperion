// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

const PLAYER = 'spotify.player.esperanto.proto.ContextPlayer';
const HEARD_AFTER = 30000;
const KEEP_DAYS = 7;
const MAX_HEARD = 3000;
const LOOK_AHEAD = 20;
const MAX_IN_A_ROW = 10;

const settings = { days: '1', notify: false, ...hyperion.storage.get('settings') };
let heard = new Map(Object.entries(hyperion.storage.get('heard') || {}));
let now = { uri: '', session: '', next: '' };
let inARow = 0;
let timer = null;
let left = 0;
let since = 0;
let states = null;
let menu = null;

const t = hyperion.t;
const id = uri => uri.split(':')[2];
const isTrack = uri => uri.startsWith('spotify:track:');
const uriOf = item => item?.contextTrack?.uri || '';

function today() {
  const d = new Date();
  return Math.floor((d.getTime() - d.getTimezoneOffset() * 60000) / 86400000);
}

function isHeard(uri) {
  const day = heard.get(id(uri));
  return day !== undefined && today() - day < Number(settings.days);
}

function save() {
  const first = today() - KEEP_DAYS;
  heard = new Map([...heard].filter(([, day]) => day > first).slice(-MAX_HEARD));
  hyperion.storage.set('heard', Object.fromEntries(heard));
  draw();
}

function pauseCount() {
  if (timer === null) return;
  clearTimeout(timer);
  timer = null;
  left -= Date.now() - since;
}

function resumeCount() {
  if (timer !== null || left <= 0 || !isTrack(now.uri)) return;
  since = Date.now();
  timer = setTimeout(() => {
    timer = null;
    left = 0;
    inARow = 0;
    heard.delete(id(now.uri));
    heard.set(id(now.uri), today());
    save();
  }, left);
}

function onState(state) {
  const uri = uriOf(state.track);
  const session = state.sessionId || '';
  const ahead = (state.nextTracks || []).map(uriOf).filter(isTrack);
  const before = now;
  now = { uri, session, next: ahead[0] || '' };

  if (uri !== before.uri) {
    pauseCount();
    left = HEARD_AFTER;
    const cameUp = isTrack(uri) && uri === before.next && session === before.session && state.track.provider !== 'queue';
    const worthIt = ahead.some(u => !isHeard(u));
    if (cameUp && !state.isPaused && isHeard(uri) && worthIt && inARow < MAX_IN_A_ROW) {
      inARow++;
      const name = state.track.contextTrack.metadata?.title;
      hyperion.call(PLAYER, 'skipNext', {}).then(() => {
        if (settings.notify) hyperion.toast(name ? t('skipped', { name }) : t('skipped_one'));
      }).catch(hyperion.log);
      return;
    }
    if (!isHeard(uri)) inARow = 0;
  }
  if (state.isPaused) pauseCount();
  else resumeCount();
}

function set(key, value) {
  settings[key] = value;
  hyperion.storage.set('settings', settings);
  draw();
}

function draw() {
  const count = [...heard.values()].filter(day => day === today()).length;
  hyperion.page([
    {
      type: 'select', title: t('days'), value: settings.days,
      options: ['1', '3', '7'].map(value => ({ value, title: t('days_' + value) })),
      onChange: value => set('days', value),
    },
    { type: 'switch', title: t('notify'), value: settings.notify, onChange: value => set('notify', value) },
    {
      type: 'button', title: t('count', { count }), hint: t('forget_hint'), label: t('forget'), disabled: heard.size === 0,
      onClick() { heard.clear(); save(); },
    },
  ]);
}

function addMenu() {
  menu?.remove();
  menu = hyperion.menu('track', t('allow'), ({ uri, title }) => {
    const was = heard.delete(id(uri));
    if (was) save();
    hyperion.toast(t(was ? 'allowed' : 'not_played', { name: title }));
  });
}

hyperion.addon({
  start() {
    draw();
    addMenu();
    hyperion.onLocale(() => { draw(); addMenu(); });
    states = hyperion.subscribe(PLAYER, 'getState', { prevTracksCap: 0, nextTracksCap: LOOK_AHEAD }, onState);
  },
  stop() {
    states?.cancel();
    pauseCount();
  },
});
