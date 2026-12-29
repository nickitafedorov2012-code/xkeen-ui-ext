/**
 * Flow Unlocker — Content Script (Isolated World)
 * Reads diagnostic status written by hook.js on documentElement and responds to popup queries.
 */
'use strict';

const DIAGNOSTIC_ATTR = 'data-flow-local-diagnostic';

chrome.runtime.onMessage.addListener((message, _sender, sendResponse) => {
  if (!message || message.type !== 'status') {
    return false;
  }
  try {
    const raw = document.documentElement?.getAttribute(DIAGNOSTIC_ATTR);
    if (!raw) {
      sendResponse({ state: 'not-loaded', applied: 0, active: false });
      return false;
    }
    const parsed = JSON.parse(raw);
    const applied = typeof parsed?.applied === 'number' ? parsed.applied : 0;
    const state = typeof parsed?.state === 'string' ? parsed.state : 'unknown';
    sendResponse({
      state,
      applied,
      active: state === 'applied' || applied > 0,
    });
  } catch {
    sendResponse({ state: 'not-loaded', applied: 0, active: false });
  }
  return false;
});
