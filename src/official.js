// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

(() => {
  window.__hyperionBtn = () => {
    if (document.getElementById('hyperion-go')) return 'ok';
    const anchor = document.querySelector('[data-testid="whats-new-feed-button"]')
      || document.querySelector('[data-testid="friend-activity-button"]')
      || document.querySelector('[data-testid="user-widget-link"]');
    if (!anchor || !anchor.parentElement) return 'wait';
    const b = document.createElement('button');
    b.id = 'hyperion-go';
    b.title = 'Перейти в Hyperion';
    b.setAttribute('aria-label', 'Перейти в Hyperion');
    const gap = parseFloat(getComputedStyle(anchor.parentElement).columnGap) || 0;
    b.style.cssText = 'width:32px;height:32px;padding:0;border:0;border-radius:50%;background:transparent;'
      + 'display:flex;align-items:center;justify-content:center;flex:none;cursor:pointer;-webkit-app-region:no-drag;'
      + 'opacity:.72;transition:opacity .15s ease,background-color .15s ease,transform .1s ease;'
      + (gap ? '' : 'margin-right:8px;');
    b.innerHTML = '<svg width="18" height="18" viewBox="0 0 200 200" aria-hidden="true"><defs>'
      + '<linearGradient id="hyperion-go-g" gradientUnits="userSpaceOnUse" x1="50" y1="0" x2="150" y2="0">'
      + '<stop offset="0" stop-color="#35B6FF"/><stop offset="1" stop-color="#8DF0FF"/></linearGradient></defs>'
      + '<g fill="none" stroke-width="30" stroke-linecap="round">'
      + '<path stroke="url(#hyperion-go-g)" stroke-linecap="butt" d="M42 100C64 78 82 80 100 100S136 122 158 100"/>'
      + '<path fill="#EEF7FF" stroke="none" d="M57 17L42 17C33.716 17 27 23.716 27 32L27 168C27 176.284 33.716 183 42 183L57 183ZM143 17L158 17C166.284 17 173 23.716 173 32L173 168C173 176.284 166.284 183 158 183L143 183Z"/></g></svg>';
    b.onmouseenter = () => { b.style.opacity = '1'; b.style.backgroundColor = 'rgba(255,255,255,.1)'; };
    b.onmouseleave = () => { b.style.opacity = '.72'; b.style.backgroundColor = 'transparent'; b.style.transform = ''; };
    b.onmousedown = () => { b.style.transform = 'scale(.92)'; };
    b.onmouseup = () => { b.style.transform = ''; };
    b.onclick = () => { window.__hyperionGo = 1; };
    anchor.parentElement.insertBefore(b, anchor);
    return 'ok';
  };
  return window.__hyperionBtn();
})()
