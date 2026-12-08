/**
 * Frontend security utilities: strict URL sanitization and sensitive storage cleanup.
 */

const SAFE_RASTER_DATA_IMAGE_RE = /^data:image\/(png|jpeg|jpg|webp|gif);base64,[A-Za-z0-9+/=]+$/i;
const HAS_SCHEME_RE = /^[a-zA-Z][a-zA-Z0-9+.-]*:/;

/**
 * Sanitize an external or relative hyperlink URL.
 * Rejects javascript:, data:, vbscript:, protocol-relative (//...) URLs, and malformed schemes.
 */
export function sanitizeExternalUrl(url: string | undefined | null, allowRelative = true): string {
  if (!url) return '#';
  const trimmed = url.trim();
  if (!trimmed) return '#';

  // Reject protocol-relative URLs (e.g., //evil.example/path) and backslash tricks
  if (trimmed.startsWith('//') || trimmed.startsWith('\\')) {
    return '#';
  }

  // Allow safe in-page fragment anchors (e.g., GFM footnotes #user-content-fn-1, #ref-1)
  if (allowRelative && trimmed.startsWith('#')) {
    if (/^#[A-Za-z0-9._:-]+$/.test(trimmed)) {
      return trimmed;
    }
    return '#';
  }

  if (allowRelative && trimmed.startsWith('/')) {
    // Reject control characters or embedded newlines
    if (/[\u0000-\u001F\u007F]/.test(trimmed)) return '#';
    return trimmed;
  }

  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol === 'http:' || parsed.protocol === 'https:') {
      return parsed.toString();
    }
  } catch {
    return '#';
  }
  return '#';
}

/**
 * Sanitize a user-entered website URL (e.g. in the Credential Vault).
 * Prepends https:// only when no URI scheme is provided; rejects unsafe schemes.
 */
export function sanitizeWebsiteUrl(url: string | undefined | null): string {
  if (!url) return '#';
  const trimmed = url.trim();
  if (!trimmed || trimmed.startsWith('//') || trimmed.startsWith('\\')) {
    return '#';
  }

  let candidate: string;
  if (HAS_SCHEME_RE.test(trimmed)) {
    if (!/^https?:\/\//i.test(trimmed)) {
      return '#';
    }
    candidate = trimmed;
  } else {
    candidate = `https://${trimmed}`;
  }

  try {
    const parsed = new URL(candidate);
    if (parsed.protocol === 'http:' || parsed.protocol === 'https:') {
      return parsed.toString();
    }
  } catch {
    return '#';
  }
  return '#';
}

/**
 * Sanitize an image/avatar URL.
 * Allows https:// URLs, single-slash relative paths, localhost http:// for dev,
 * and base64 raster data URIs (explicitly rejects SVG data URIs and javascript:).
 */
export function sanitizeImageUrl(url: string | undefined | null): string | null {
  if (!url) return null;
  const trimmed = url.trim();
  if (!trimmed || trimmed.startsWith('//') || trimmed.startsWith('\\')) {
    return null;
  }

  if (trimmed.startsWith('/')) {
    return /[\u0000-\u001F\u007F]/.test(trimmed) ? null : trimmed;
  }

  if (SAFE_RASTER_DATA_IMAGE_RE.test(trimmed)) {
    return trimmed;
  }

  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol === 'https:') {
      return parsed.toString();
    }
    if (
      parsed.protocol === 'http:' &&
      (parsed.hostname === 'localhost' || parsed.hostname === '127.0.0.1')
    ) {
      return parsed.toString();
    }
  } catch {
    return null;
  }
  return null;
}

const SENSITIVE_EXACT_KEYS = [
  'hive_token',
  'token',
  'hive_user',
  'cleo_device_token',
  'hive_active_session_id',
  'hive_last_selected_project_id',
  'hive_last_selected_project_name',
  'mlkem_encrypted_secret',
  'mlkem_storage_iv',
  'mlkem_public_key',
  'mlkem_established_at',
];

const SENSITIVE_PREFIXES = [
  'hive_messages_',
  'hive_session_project_',
  'mlkem_',
];

function purgeStorage(storage: Storage | undefined): void {
  if (!storage) return;
  try {
    for (const key of SENSITIVE_EXACT_KEYS) {
      storage.removeItem(key);
    }
    const keysToRemove: string[] = [];
    for (let i = 0; i < storage.length; i++) {
      const key = storage.key(i);
      if (key && SENSITIVE_PREFIXES.some((prefix) => key.startsWith(prefix))) {
        keysToRemove.push(key);
      }
    }
    for (const key of keysToRemove) {
      storage.removeItem(key);
    }
  } catch {
    // Ignore storage access errors (e.g., restricted environments)
  }
}

/**
 * Purge all sensitive session tokens, cached chat transcripts, project bindings,
 * and legacy ML-KEM keys from both localStorage and sessionStorage.
 * Preserves the user's Argon2id-encrypted local vault blobs unless explicitly reset.
 */
export function clearSensitiveBrowserStorage(): void {
  if (typeof window === 'undefined') return;
  purgeStorage(window.localStorage);
  purgeStorage(window.sessionStorage);
}
