import { ml_kem768 } from '@noble/post-quantum/ml-kem.js';

const LEGACY_STORAGE_KEYS = [
  'mlkem_encrypted_secret',
  'mlkem_storage_iv',
  'mlkem_public_key',
  'mlkem_established_at',
];

const MLKEM_768_PUBLIC_KEY_BYTES = 1184;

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
  public readonly data: any;

  constructor(message: string, status: number, data?: any) {
    super(message);
    this.name = 'MlkemApiError';
    this.status = status;
    this.isApplicationError = status >= 400 && status < 500;
    this.data = data;
  }
}

export interface MlkemSession {
  sessionId: string;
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

function isMlkemSessionMismatch(status: number, errMsg: string): boolean {
  if (status !== 400 && status !== 401) return false;
  return /ml-?kem|decrypt|cipher|re-handshake|session expired|unknown.*session|missing session_id/i.test(errMsg);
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
   * Import a client-generated 256-bit shared secret as a non-extractable Web Crypto AES-256-GCM key.
   * Zeroizes the raw key buffer immediately after import and never persists keys to localStorage.
   */
  public static async saveSessionBytes(
    sessionId: string,
    sharedSecretBytes: Uint8Array,
    publicKeyHex: string
  ): Promise<MlkemSession> {
    purgeLegacyLocalStorageKeys();

    const cryptoKey = await window.crypto.subtle.importKey(
      'raw',
      toArrayBuffer(sharedSecretBytes),
      { name: 'AES-GCM' },
      false,
      ['encrypt', 'decrypt']
    );
    sharedSecretBytes.fill(0);

    const session: MlkemSession = {
      sessionId,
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
   * Establish a unique per-session ML-KEM-768 (FIPS 203) shared secret via client-side encapsulation.
   * The raw shared secret is derived locally on the client and NEVER transmitted over the network.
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
        const pubKeyHex: string = pkData.encapsulation_key_hex || '';
        const pubKeyBytes = hexToBytes(pubKeyHex);
        if (pubKeyBytes.length !== MLKEM_768_PUBLIC_KEY_BYTES) {
          throw new Error(`Invalid ML-KEM-768 public key length: ${pubKeyBytes.length}`);
        }

        // Genuine client-side FIPS 203 ML-KEM-768 encapsulation with fresh browser CSPRNG entropy
        const { cipherText, sharedSecret } = ml_kem768.encapsulate(pubKeyBytes);
        const ciphertextHex = bytesToHex(cipherText);

        try {
          const exRes = await fetch(`${apiUrl}/api/mlkem/exchange`, {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ ciphertext_hex: ciphertextHex }),
          });
          if (!exRes.ok) throw new Error(`ML-KEM exchange failed (HTTP ${exRes.status})`);
          const exData = await exRes.json();

          if (!exData.session_id) {
            throw new Error('ML-KEM exchange returned empty session_id');
          }

          return await this.saveSessionBytes(exData.session_id, sharedSecret, pubKeyHex);
        } catch (err) {
          sharedSecret.fill(0);
          throw err;
        }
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
   * Send End-to-End Encrypted REST API Request using per-session ML-KEM-768 + AES-256-GCM.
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
    const token = sessionStorage.getItem('hive_token') || sessionStorage.getItem('token');
    if (token && !headers['Authorization']) {
      headers['Authorization'] = `Bearer ${token}`;
    }

    const res = await fetch(fullUrl, {
      method: 'POST',
      headers,
      body: JSON.stringify({
        session_id: session.sessionId,
        ciphertext_hex: ciphertextHex,
        iv_hex: ivHex,
      }),
    });

    if (!res.ok) {
      let initialErrData = await res.json().catch(() => ({}));
      if (initialErrData.encrypted && initialErrData.response_ciphertext_hex && initialErrData.response_iv_hex) {
        try {
          const decryptedErr = await this.decryptWithCryptoKey(
            session.cryptoKey,
            initialErrData.response_ciphertext_hex,
            initialErrData.response_iv_hex
          );
          initialErrData = JSON.parse(decryptedErr);
        } catch (_) {}
      }
      const initialErrMsg = String(initialErrData.error || initialErrData.message || '');

      if (isMlkemSessionMismatch(res.status, initialErrMsg)) {
        // Key mismatch / server restart / TTL expiry: rotate session and retry once
        this.clearSession();
        const freshSession = await this.ensureSession();
        const freshPayload = await this.encryptWithCryptoKey(freshSession.cryptoKey, jsonText);
        const retryRes = await fetch(fullUrl, {
          method: 'POST',
          headers,
          body: JSON.stringify({
            session_id: freshSession.sessionId,
            ciphertext_hex: freshPayload.ciphertextHex,
            iv_hex: freshPayload.ivHex,
          }),
        });
        if (!retryRes.ok) {
          let retryErrData = await retryRes.json().catch(() => ({}));
          if (retryErrData.encrypted && retryErrData.response_ciphertext_hex && retryErrData.response_iv_hex) {
            try {
              const decryptedRetryErr = await this.decryptWithCryptoKey(
                freshSession.cryptoKey,
                retryErrData.response_ciphertext_hex,
                retryErrData.response_iv_hex
              );
              retryErrData = JSON.parse(decryptedRetryErr);
            } catch (_) {}
          }
          throw new MlkemApiError(
            retryErrData.error || retryErrData.message || `HTTP ${retryRes.status}`,
            retryRes.status,
            retryErrData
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

      throw new MlkemApiError(initialErrMsg || `HTTP ${res.status}`, res.status, initialErrData);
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
   * Sync vault credentials / projects / encrypted RPC events over WebSocket with per-session ML-KEM AES-256-GCM.
   */
  public static async sendEncryptedWsVaultSync(payload: object, allowRetry: boolean = true): Promise<any> {
    const session = await this.ensureSession();
    const token = sessionStorage.getItem('hive_token') || sessionStorage.getItem('token') || '';
    const fullPayload = { token, ...payload };
    const jsonText = JSON.stringify(fullPayload);
    const { ciphertextHex, ivHex } = await this.encryptWithCryptoKey(session.cryptoKey, jsonText);

    try {
      return await new Promise((resolve, reject) => {
        const socket = new WebSocket(getWsUrl());
        const timeout = setTimeout(() => {
          socket.close();
          reject(new Error('WebSocket vault sync timed out'));
        }, 10000);

        socket.onopen = () => {
          socket.send(
            JSON.stringify({
              event: 'vault_sync',
              session_id: session.sessionId,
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
              const err: any = new Error(data.message || 'WebSocket vault sync error');
              err.code = data.code;
              reject(err);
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
    } catch (err: any) {
      if (allowRetry && (err?.code === 'MLKEM_SESSION_EXPIRED' || err?.code === 'MLKEM_DECRYPT_ERROR')) {
        this.clearSession();
        return this.sendEncryptedWsVaultSync(payload, false);
      }
      throw err;
    }
  }
}

// Immediately clean any legacy plaintext/weakly-obfuscated localStorage ML-KEM entries
purgeLegacyLocalStorageKeys();
