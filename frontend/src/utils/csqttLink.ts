export const MAX_LINKS = 6;

export interface ParsedCsqttProfile {
  host: string;
  port: number;
  password: string;
  hashes?: string[];
  token?: string;
  power?: number;
}

function repairGluedQuery(query: string): string | null {
  const match = /^v=2host=([a-z0-9.-]+)&?peer=([0-9]+)&?password=([^&]+)$/i.exec(query);
  if (!match || /(?:v|host|peer|password|client|hashes|token|workers|power)=/i.test(match[3])) return null;
  return `v=2&host=${match[1]}&peer=${match[2]}&password=${match[3]}`;
}

function parsePort(value: string): number | null {
  if (!/^\d+$/.test(value)) return null;
  const port = Number(value);
  return Number.isInteger(port) && port > 0 && port <= 65535 ? port : null;
}

function isValidIpv4(host: string): boolean {
  const parts = host.split('.');
  if (parts.length !== 4) return false;
  return parts.every((p) => /^(?:0|[1-9]\d{0,2})$/.test(p) && Number(p) <= 255);
}

function isValidIpv6(host: string): boolean {
  // Strip optional zone ID? Reject zone IDs in URLs; only hex groups, ':' and optional IPv4 tail.
  if (!host.includes(':') || /:::/.test(host)) return false;
  const doubleColonParts = host.split('::');
  if (doubleColonParts.length > 2) return false;

  const parseGroups = (segment: string, allowIpv4Tail: boolean): number | null => {
    if (segment === '') return 0;
    const parts = segment.split(':');
    let count = 0;
    for (let i = 0; i < parts.length; i++) {
      const part = parts[i];
      if (allowIpv4Tail && i === parts.length - 1 && part.includes('.')) {
        if (!isValidIpv4(part)) return null;
        count += 2;
      } else {
        if (!/^[0-9a-f]{1,4}$/i.test(part)) return null;
        count += 1;
      }
    }
    return count;
  };

  if (doubleColonParts.length === 2) {
    const leftCount = parseGroups(doubleColonParts[0], false);
    const rightCount = parseGroups(doubleColonParts[1], true);
    if (leftCount === null || rightCount === null) return false;
    return leftCount + rightCount <= 7;
  }

  const totalCount = parseGroups(host, true);
  return totalCount === 8;
}

function isLoopbackOrUnspecifiedIpv6(host: string): boolean {
  const lower = host.toLowerCase();
  // Reject IPv4-mapped loopback or unspecified (e.g. ::ffff:127.0.0.1, ::ffff:0.0.0.0)
  const mappedMatch = /^::ffff:(\d+\.\d+\.\d+\.\d+)$/.exec(lower);
  if (mappedMatch) {
    const ip = mappedMatch[1];
    return ip === '0.0.0.0' || ip.startsWith('127.');
  }
  // Expand compressed IPv6 to 8 16-bit numbers (only when pure hex)
  if (lower.includes('.')) return false;
  const [leftRaw, rightRaw] = lower.split('::');
  const left = leftRaw ? leftRaw.split(':') : [];
  const right = rightRaw !== undefined ? (rightRaw ? rightRaw.split(':') : []) : [];
  const missing = rightRaw !== undefined ? 8 - left.length - right.length : 0;
  if (missing < 0) return true;
  const full = [...left, ...Array(missing).fill('0'), ...right].map((g) => parseInt(g, 16));
  if (full.length !== 8 || full.some((n) => Number.isNaN(n))) return true;
  const allZero = full.every((n) => n === 0);
  const isLoopback = full.slice(0, 7).every((n) => n === 0) && full[7] === 1;
  return allZero || isLoopback;
}

function isUsableHost(host: string): boolean {
  const lower = host.toLowerCase();
  if (!lower || lower === 'localhost' || lower.endsWith('.localhost')) return false;

  if (lower.includes(':')) {
    if (!isValidIpv6(lower)) return false;
    if (isLoopbackOrUnspecifiedIpv6(lower)) return false;
    return true;
  }

  if (/^\d+(?:\.\d+)*$/.test(lower)) {
    if (!isValidIpv4(lower)) return false;
    if (lower === '0.0.0.0' || lower.startsWith('127.')) return false;
    return true;
  }

  if (lower.length > 253 || lower.startsWith('.') || lower.endsWith('.') || lower.includes('..')) {
    return false;
  }
  return /^[a-z0-9.-]{1,253}$/i.test(lower);
}

export function parseCsqttLink(raw: string): ParsedCsqttProfile | null {
  const trimmed = raw.trim();
  if (!trimmed.toLowerCase().startsWith('csqtt://')) {
    return null;
  }

  // Формат v2: csqtt://connect?v=2&host=...&peer=46000&password=...
  if (trimmed.toLowerCase().startsWith('csqtt://connect?')) {
    let queryPart = trimmed.substring(trimmed.indexOf('?') + 1);
    // A literal plus is data in CSQTT links, not a form-encoded space.
    let params = new URLSearchParams(queryPart.replace(/\+/g, '%2B'));
    // Only attempt the legacy repair when the structured query is incomplete.
    if (!params.has('host') || !params.has('peer') || !params.has('password')) {
      const fixed = repairGluedQuery(queryPart);
      if (!fixed) return null;
      queryPart = fixed;
      params = new URLSearchParams(queryPart.replace(/\+/g, '%2B'));
    }

    if (/%(?![0-9a-fA-F]{2})/.test(queryPart) || params.get('v') !== '2') return null;
    const seen = new Set<string>();
    for (const key of params.keys()) {
      if (seen.has(key)) return null;
      seen.add(key);
    }
    if (params.has('power') && params.has('workers')) return null;

    const host = params.get('host');
    const peerStr = params.get('peer')?.trim();
    const password = params.get('password')?.trim();
    const hashesRaw = queryPart.split('&').find((part) => part.startsWith('hashes='))?.slice(7);

    if (!host || !isUsableHost(host) || !password) {
      return null;
    }

    const port = peerStr ? parsePort(peerStr) : null;
    if (port === null) {
      return null;
    }

    let hashes: string[] | undefined;
    if (hashesRaw !== undefined) {
      try {
        hashes = hashesRaw.split(/[+,]/).map((h) => decodeURIComponent(h).trim()
          .replace(/^(?:https?:\/\/)?(?:m\.)?vk\.(?:com|ru)\/call\/join\//i, '')
          .replace(/[?#].*$/, '').replace(/\/$/, ''));
      } catch {
        return null;
      }
      if (hashes.length > MAX_LINKS || hashes.some((h) => !/^[a-z0-9_-]{16,128}$/i.test(h)) || new Set(hashes).size !== hashes.length) return null;
    }
    const token = params.get('token') ?? undefined;
    if (token !== undefined && (!token || token.length > 4096 || /\s/.test(token))) return null;
    if (token && hashes?.length) return null;
    const rawPower = params.get('power') ?? params.get('workers');
    let power: number | undefined;
    if (rawPower !== null) {
      if (!/^\d+$/.test(rawPower)) return null;
      const value = Number(rawPower);
      if (!Number.isSafeInteger(value) || value <= 0) return null;
      power = Math.min(100, Math.max(10, value));
    }

    return {
      host,
      port,
      password,
      hashes,
      token,
      power,
    };
  }

  // Формат legacy: csqtt://password@host:port
  const withoutScheme = trimmed.substring('csqtt://'.length);
  const atIndex = withoutScheme.lastIndexOf('@');
  if (atIndex <= 0 || atIndex === withoutScheme.length - 1) {
    return null;
  }

  let password = '';
  try {
    password = decodeURIComponent(withoutScheme.substring(0, atIndex));
  } catch {
    password = withoutScheme.substring(0, atIndex);
  }

  const address = withoutScheme.substring(atIndex + 1);
  let host = '';
  let port: number | null = null;

  if (address.startsWith('[')) {
    const closeBracket = address.indexOf(']');
    if (closeBracket === -1) return null;
    host = address.substring(1, closeBracket);
    const rest = address.substring(closeBracket + 1);
    if (rest.startsWith(':')) port = parsePort(rest.substring(1));
  } else {
    const parts = address.split(':');
    host = parts[0];
    if (parts.length === 2) port = parsePort(parts[1]);
  }

  if (!host || !isUsableHost(host) || !password || port === null) {
    return null;
  }

  return {
    host,
    port,
    password,
  };
}
