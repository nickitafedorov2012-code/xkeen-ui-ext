/**
 * Flow Unlocker — MAIN-world Hook for Google Flow (https://flow.google.com/*)
 * Patches the cPZSdc batchexecute config response so regional availability flag (index 30) is true.
 * Auditable plain-text implementation (no obfuscation, zero external network calls).
 */
(function () {
  'use strict';

  const BATCH_PATH = '/_/AiSandboxAngularFrontend/data/batchexecute';
  const TARGET_RPC_ID = 'cPZSdc';
  const FLAG_INDEX = 30;
  const MIN_CONFIG_LEN = 32;
  const DIAGNOSTIC_ATTR = 'data-flow-local-diagnostic';
  const LOG_PREFIX = '[Flow local diagnostic]';

  function patch(rawBody) {
    const lines = String(rawBody).split('\n');
    let beforeValue;
    let patchedCount = 0;

    for (let i = 0; i < lines.length; i++) {
      if (!lines[i].startsWith('[[')) continue;
      let frame;
      try {
        frame = JSON.parse(lines[i]);
      } catch {
        continue;
      }

      let frameModified = false;
      for (const entry of frame) {
        if (!Array.isArray(entry) || entry[0] !== 'wrb.fr' || entry[1] !== TARGET_RPC_ID) {
          continue;
        }
        const config = JSON.parse(entry[2]);
        if (
          !Array.isArray(config) ||
          config.length < MIN_CONFIG_LEN ||
          (config[FLAG_INDEX] !== null && typeof config[FLAG_INDEX] !== 'boolean')
        ) {
          throw new Error('Unexpected config schema');
        }
        beforeValue = config[FLAG_INDEX];
        config[FLAG_INDEX] = true;
        patchedCount++;
        entry[2] = JSON.stringify(config);
        frameModified = true;
      }

      if (frameModified) {
        const prevLine = lines[i].replace(/\r$/, '');
        const declaredLen = Number(lines[i - 1]);
        const byteLen = (s) => new TextEncoder().encode(s).length;
        const charLen = (s) => s.length;
        const measurer = [byteLen, charLen].find((fn) => [0, 1, 2].includes(declaredLen - fn(prevLine)));
        if (!measurer) {
          throw new Error('Unexpected frame length');
        }
        const updatedLine = JSON.stringify(frame);
        lines[i - 1] = String(declaredLen + measurer(updatedLine) - measurer(prevLine));
        lines[i] = updatedLine;
      }
    }

    if (patchedCount !== 1) {
      throw new Error('Expected one config response');
    }

    return { body: lines.join('\n'), before: beforeValue };
  }

  if (typeof module === 'object' && module && module.exports) {
    module.exports = { patch };
  }

  if (typeof window === 'undefined' || typeof XMLHttpRequest === 'undefined') {
    return;
  }

  const diagnostic = { state: 'armed', applied: 0, before: undefined };

  function publishDiagnostic() {
    window.__flowLocalDiagnostic = diagnostic;
    const serialized = JSON.stringify(diagnostic);
    const applyAttr = () => {
      try {
        document.documentElement?.setAttribute(DIAGNOSTIC_ATTR, serialized);
      } catch {
        // ignore if DOM not ready
      }
    };
    if (document.documentElement) {
      applyAttr();
    } else {
      document.addEventListener('DOMContentLoaded', applyAttr, { once: true });
    }
    try {
      console.info(LOG_PREFIX, serialized);
    } catch {
      // ignore console errors
    }
  }

  publishDiagnostic();

  function isTargetUrl(url) {
    try {
      const parsed = new URL(String(url), window.location?.href || 'https://flow.google.com');
      if (parsed.pathname !== BATCH_PATH) return false;
      const rpcids = parsed.searchParams.get('rpcids') || '';
      return rpcids.split(',').includes(TARGET_RPC_ID);
    } catch {
      return false;
    }
  }

  const xhrProto = XMLHttpRequest.prototype;
  const origOpen = xhrProto.open;
  const origResponseTextDesc = Object.getOwnPropertyDescriptor(xhrProto, 'responseText');
  const origResponseDesc = Object.getOwnPropertyDescriptor(xhrProto, 'response');
  const targetXhrs = new WeakSet();
  const patchedBodies = new WeakMap();

  xhrProto.open = function (method, url, ...rest) {
    if (isTargetUrl(url)) {
      targetXhrs.add(this);
    } else {
      targetXhrs.delete(this);
    }
    patchedBodies.delete(this);
    return origOpen.call(this, method, url, ...rest);
  };

  function getPatchedText(xhr, getter) {
    const raw = getter.call(xhr);
    if (!targetXhrs.has(xhr) || xhr.readyState !== 4 || typeof raw !== 'string') {
      return raw;
    }
    if (patchedBodies.has(xhr)) {
      return patchedBodies.get(xhr);
    }
    try {
      const result = patch(raw);
      patchedBodies.set(xhr, result.body);
      diagnostic.state = 'applied';
      diagnostic.applied += 1;
      diagnostic.before = result.before;
      publishDiagnostic();
      return result.body;
    } catch (err) {
      diagnostic.state = 'schema mismatch — unchanged';
      publishDiagnostic();
      return raw;
    }
  }

  if (origResponseTextDesc && origResponseTextDesc.configurable && origResponseTextDesc.get) {
    Object.defineProperty(xhrProto, 'responseText', {
      configurable: true,
      enumerable: origResponseTextDesc.enumerable,
      get() {
        return getPatchedText(this, origResponseTextDesc.get);
      },
    });
  }

  if (origResponseDesc && origResponseDesc.configurable && origResponseDesc.get) {
    Object.defineProperty(xhrProto, 'response', {
      configurable: true,
      enumerable: origResponseDesc.enumerable,
      get() {
        const raw = origResponseDesc.get.call(this);
        if (typeof raw === 'string') {
          return getPatchedText(this, origResponseDesc.get);
        }
        return raw;
      },
    });
  }
})();
