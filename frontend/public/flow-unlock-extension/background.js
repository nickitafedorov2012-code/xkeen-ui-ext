/**
 * Flow Unlocker — Background Service Worker (MV3)
 * Registers/unregisters the MAIN-world hook script for https://flow.google.com/*
 */
'use strict';

const SCRIPT_ID = 'flow-helper';
const HOOK_SCRIPT = {
  id: SCRIPT_ID,
  matches: ['https://flow.google.com/*'],
  js: ['hook.js'],
  runAt: 'document_start',
  world: 'MAIN',
  persistAcrossSessions: true,
};

async function setHookEnabled(enabled) {
  const existing = await chrome.scripting.getRegisteredContentScripts({ ids: [SCRIPT_ID] });
  if (enabled) {
    if (existing.length === 0) {
      await chrome.scripting.registerContentScripts([HOOK_SCRIPT]);
    }
  } else if (existing.length > 0) {
    await chrome.scripting.unregisterContentScripts({ ids: [SCRIPT_ID] });
  }
}

chrome.runtime.onInstalled.addListener(() => {
  setHookEnabled(true).catch((err) => {
    console.warn('Flow Helper setup failed:', err?.message || err);
  });
});

chrome.runtime.onMessage.addListener((message, _sender, sendResponse) => {
  if (!message || message.type !== 'setEnabled') {
    return false;
  }
  setHookEnabled(Boolean(message.enabled))
    .then(() => sendResponse({ ok: true }))
    .catch((err) => sendResponse({ ok: false, error: err?.message || String(err) }));
  return true;
});
