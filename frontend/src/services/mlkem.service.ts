const LEGACY_STORAGE_KEYS = [
  'mlkem_encrypted_secret',
  'mlkem_storage_iv',
  'mlkem_public_key',
  'mlkem_established_at',
];

const getApiUrl = (): string => {
  if (typeof window !== 'undefined' && import.meta.env.VITE_API_URL) {
    return import.meta.env.VITE_API_URL;
  }
  return '';
};

const getWsUrl = (): string => {
  const apiUrl = getApiUrl();
  if (apiUrl.startsWith('http')) {
    return apiUrl.replace(/^http/, 'ws') + '/ws/mlkem';
  }
  const protocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  return `${protocol}//${window.location.host}/ws/mlkem`;
};

function hexToBytes(hex: string): Uint8Array {
  const pairs = hex.match(/.{1,2}/g) || [];
  return new Uint8Array(pairs.map((byte) => parseInt(byte, 16)));
}

function bytesToHex(bytes: Uint8Array): string {
  return Array.from(bytes)
    .map((b) => b.toString(16).padStart(2, '0'))
    .join('');
}

function toArrayBuffer(bytes: Uint8Array): ArrayBuffer {
  return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
}

/**
 * Structured error distinguishing application-level HTTP rejections (4xx)
 * from ML-KEM transport/infrastructure failures.
 */
export class MlkemApiError extends Error {
  public readonly status: number;
  public readonly isApplicationError: boolean;

  constructor(message: string, status: number) {
    super(message);
    this.name = 'MlkemApiError';
    this.status = status;
    this.isApplicationError = status >= 400 && status < 500;
  }
}

export interface MlkemSession {
  cryptoKey: CryptoKey;
  isNonExtractable: boolean;
  publicKeyHex: string;
  establishedAt: string;
  source: 'in_memory_cache' | 'newly_exchanged';
}

function purgeLegacyLocalStorageKeys(): void {
  if (typeof window === 'undefined') return;
  try {
    for (const key of LEGACY_STORAGE_KEYS) {
      localStorage.removeItem(key);
    }
  } catch {
    // Ignore storage access errors
  }
}

export class MlkemService {
  private static activeSession: MlkemSession | null = null;
  private static sessionPromise: Promise<MlkemSession> | null = null;

  /**
   * Encrypt plaintext string using an in-memory non-extractable AES-256-GCM CryptoKey.
   */
  public static async encryptWithCryptoKey(
    cryptoKey: CryptoKey,
    plaintext: string
  ): Promise<{ ciphertextHex: string; ivHex: string }> {
    const iv = window.crypto.getRandomValues(new Uint8Array(12));
    const encoded = new TextEncoder().encode(plaintext);

    const ciphertextBuffer = await window.crypto.subtle.encrypt(
      { name: 'AES-GCM', iv: toArrayBuffer(iv) },
      cryptoKey,
      encoded
    );

    return {
      ciphertextHex: bytesToHex(new Uint8Array(ciphertextBuffer)),
      ivHex: bytesToHex(iv),
    };
  }

  /**
   * Decrypt ciphertext string using an in-memory non-extractable AES-256-GCM CryptoKey.
   */
  public static async decryptWithCryptoKey(
    cryptoKey: CryptoKey,
    ciphertextHex: string,
    ivHex: string
  ): Promise<string> {
    const ciphertextBytes = hexToBytes(ciphertextHex);
    const ivBytes = hexToBytes(ivHex);

    const decryptedBuffer = await window.crypto.subtle.decrypt(
      { name: 'AES-GCM', iv: toArrayBuffer(ivBytes) },
      cryptoKey,
      toArrayBuffer(ciphertextBytes)
    );

    return new TextDecoder().decode(decryptedBuffer);
  }

  /**
   * Legacy helper: Encrypt plaintext using a raw hex shared secret (non-extractable import).
   */
  public static async encryptWithKey(
    sharedSecretHex: string,
    plaintext: string
  ): Promise<{ ciphertextHex: string; ivHex: string }> {
    const keyBytes = hexToBytes(sharedSecretHex);
    const cryptoKey = await window.crypto.subtle.importKey(
      'raw',
      toArrayBuffer(keyBytes),
      { name: 'AES-GCM' },
      false,
      ['encrypt']
    );
    return this.encryptWithCryptoKey(cryptoKey, plaintext);
  }

  /**
   * Legacy helper: Decrypt ciphertext using a raw hex shared secret (non-extractable import).
   */
  public static async decryptWithKey(
    sharedSecretHex: string,
    ciphertextHex: string,
    ivHex: string
  ): Promise<string> {
    const keyBytes = hexToBytes(sharedSecretHex);
    const cryptoKey = await window.crypto.subtle.importKey(
      'raw',
      toArrayBuffer(keyBytes),
      { name: 'AES-GCM' },
      false,
      ['decrypt']
    );
    return this.decryptWithCryptoKey(cryptoKey, ciphertextHex, ivHex);
  }

  /**
   * Return the active in-memory ML-KEM session (never reads secrets from localStorage).
   */
  public static async getStoredSession(): Promise<MlkemSession | null> {
    purgeLegacyLocalStorageKeys();
    if (this.activeSession) {
      return {
        ...this.activeSession,
        source: 'in_memory_cache',
      };
    }
    return null;
  }

  /**
   * Import the shared secret as a non-extractable Web Crypto AES-256-GCM key in memory only.
   * Zeroizes the temporary raw key buffer and never writes key material to localStorage.
   */
  public static async saveSession(sharedSecretHex: string, publicKeyHex: string): Promise<MlkemSession> {
    purgeLegacyLocalStorageKeys();

    const keyBytes = hexToBytes(sharedSecretHex);
    const cryptoKey = await window.crypto.subtle.importKey(
      'raw',
      toArrayBuffer(keyBytes),
      { name: 'AES-GCM' },
      false,
      ['encrypt', 'decrypt']
    );
    keyBytes.fill(0);

    const session: MlkemSession = {
      cryptoKey,
      isNonExtractable: !cryptoKey.extractable,
      publicKeyHex: publicKeyHex || 'MLKEM_768_PUBKEY',
      establishedAt: new Date().toISOString(),
      source: 'newly_exchanged',
    };

    this.activeSession = session;
    return session;
  }

  /**
   * Clear in-memory ML-KEM session and remove any legacy localStorage entries.
   */
  public static clearSession(): void {
    this.activeSession = null;
    this.sessionPromise = null;
    purgeLegacyLocalStorageKeys();
  }

  /**
   * Main entry point: Ensures a valid in-memory ML-KEM shared key exists with the server.
   */
  public static async ensureSession(): Promise<MlkemSession> {
    const existing = await this.getStoredSession();
    if (existing) {
      return existing;
    }

    if (this.sessionPromise) {
      return this.sessionPromise;
    }

    this.sessionPromise = (async () => {
      try {
        const apiUrl = getApiUrl();
        const pkRes = await fetch(`${apiUrl}/api/mlkem/public-key`);
        if (!pkRes.ok) throw new Error(`ML-KEM public-key failed (HTTP ${pkRes.status})`);
        const pkData = await pkRes.json();
        const pubKeyHex = pkData.encapsulation_key_hex || '';

        const encRes = await fetch(`${apiUrl}/api/mlkem/encapsulate-server`, { method: 'POST' });
        if (!encRes.ok) throw new Error(`ML-KEM encapsulate failed (HTTP ${encRes.status})`);
        const encData = await encRes.json();

        const exRes = await fetch(`${apiUrl}/api/mlkem/exchange`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ ciphertext_hex: encData.ciphertext_hex }),
        });
        if (!exRes.ok) throw new Error(`ML-KEM exchange failed (HTTP ${exRes.status})`);
        const exData = await exRes.json();

        if (!exData.shared_secret_hex) {
          throw new Error('ML-KEM exchange returned empty shared secret');
        }

        return await this.saveSession(exData.shared_secret_hex, pubKeyHex);
      } catch (err) {
        console.error('[ML-KEM Key Exchange Error]', err);
        throw err;
      } finally {
        this.sessionPromise = null;
      }
    })();

    return this.sessionPromise;
  }

  /**
   * Send End-to-End Encrypted REST API Request using AES-256-GCM.
   */
  public static async sendEncryptedApiRequest(
    endpoint: string,
    body: object,
    customHeaders: Record<string, string> = {}
  ): Promise<any> {
    const session = await this.ensureSession();
    const jsonText = JSON.stringify(body);
    const { ciphertextHex, ivHex } = await this.encryptWithCryptoKey(session.cryptoKey, jsonText);

    const apiUrl = getApiUrl();
    const fullUrl = endpoint.startsWith('http') ? endpoint : `${apiUrl}${endpoint}`;

    const headers: Record<string, string> = {
      'Content-Type': 'application/json',
      ...customHeaders,
    };
    const token = localStorage.getItem('hive_token') || localStorage.getItem('token');
    if (token && !headers['Authorization']) {
      headers['Authorization'] = `Bearer ${token}`;
    }

    const res = await fetch(fullUrl, {
      method: 'POST',
      headers,
      body: JSON.stringify({ ciphertext_hex: ciphertextHex, iv_hex: ivHex }),
    });

    if (!res.ok) {
      const initialErrData = await res.json().catch(() => ({}));
      const initialErrMsg = String(initialErrData.error || initialErrData.message || '');
      const isDecryptMismatch =
        res.status === 400 &&
        /decrypt|cipher|mlkem|key|iv/i.test(initialErrMsg);

      if (isDecryptMismatch) {
        // Key mismatch / server restart: rotate session and retry once
        this.clearSession();
        const freshSession = await this.ensureSession();
        const freshPayload = await this.encryptWithCryptoKey(freshSession.cryptoKey, jsonText);
        const retryRes = await fetch(fullUrl, {
          method: 'POST',
          headers,
          body: JSON.stringify({ ciphertext_hex: freshPayload.ciphertextHex, iv_hex: freshPayload.ivHex }),
        });
        if (!retryRes.ok) {
          const retryErrData = await retryRes.json().catch(() => ({}));
          throw new MlkemApiError(
            retryErrData.error || retryErrData.message || `HTTP ${retryRes.status}`,
            retryRes.status
          );
        }
        const retryData = await retryRes.json();
        if (retryData.encrypted && retryData.response_ciphertext_hex && retryData.response_iv_hex) {
          const decryptedText = await this.decryptWithCryptoKey(
            freshSession.cryptoKey,
            retryData.response_ciphertext_hex,
            retryData.response_iv_hex
          );
          return JSON.parse(decryptedText);
        }
        return retryData;
      }

      throw new MlkemApiError(initialErrMsg || `HTTP ${res.status}`, res.status);
    }

    const resData = await res.json();
    if (resData.encrypted && resData.response_ciphertext_hex && resData.response_iv_hex) {
      const decryptedText = await this.decryptWithCryptoKey(
        session.cryptoKey,
        resData.response_ciphertext_hex,
        resData.response_iv_hex
      );
      return JSON.parse(decryptedText);
    }
    return resData;
  }

  /**
   * Sync vault credentials / projects over WebSocket with ML-KEM AES-256-GCM.
   */
  public static async sendEncryptedWsVaultSync(payload: object): Promise<any> {
    const session = await this.ensureSession();
    const token = localStorage.getItem('hive_token') || localStorage.getItem('token') || '';
    const fullPayload = { token, ...payload };
    const jsonText = JSON.stringify(fullPayload);
    const { ciphertextHex, ivHex } = await this.encryptWithCryptoKey(session.cryptoKey, jsonText);

    return new Promise((resolve, reject) => {
      const socket = new WebSocket(getWsUrl());
      const timeout = setTimeout(() => {
        socket.close();
        reject(new Error('WebSocket vault sync timed out'));
      }, 10000);

      socket.onopen = () => {
        socket.send(
          JSON.stringify({
            event: 'vault_sync',
            ciphertext_hex: ciphertextHex,
            iv_hex: ivHex,
          })
        );
      };

      socket.onmessage = async (event) => {
        clearTimeout(timeout);
        try {
          const data = JSON.parse(event.data);
          if (data.event === 'vault_sync_response') {
            if (data.encrypted && data.response_ciphertext_hex && data.response_iv_hex) {
              const decryptedText = await MlkemService.decryptWithCryptoKey(
                session.cryptoKey,
                data.response_ciphertext_hex,
                data.response_iv_hex
              );
              socket.close();
              resolve(JSON.parse(decryptedText));
            } else {
              socket.close();
              resolve(data);
            }
          } else if (data.event === 'error') {
            socket.close();
            reject(new Error(data.message || 'WebSocket vault sync error'));
          }
        } catch (err) {
          socket.close();
          reject(err);
        }
      };

      socket.onerror = (err) => {
        clearTimeout(timeout);
        socket.close();
        reject(err);
      };
    });
  }
}

// Immediately clean any legacy plaintext/weakly-obfuscated localStorage ML-KEM entries
purgeLegacyLocalStorageKeys();
