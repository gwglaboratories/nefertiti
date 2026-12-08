import { argon2id } from 'hash-wasm';
import type { CredentialItem, VaultPayload, VaultMetadata, EncryptedVaultData } from '../types/credential.types';

const STORAGE_KEY_META = 'nefertiti_vault_meta';
const STORAGE_KEY_DATA = 'nefertiti_vault_data';
const VERIFIER_MAGIC = 'NEFERTITI_VAULT_VALID_KEY_V1';

// Encoding helpers
function uint8ArrayToBase64(bytes: Uint8Array): string {
  let binary = '';
  const len = bytes.byteLength;
  for (let i = 0; i < len; i++) {
    binary += String.fromCharCode(bytes[i]);
  }
  return window.btoa(binary);
}

function base64ToUint8Array(base64: string): Uint8Array {
  const binary = window.atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

function toArrayBuffer(typedArray: Uint8Array): ArrayBuffer {
  return typedArray.buffer.slice(
    typedArray.byteOffset,
    typedArray.byteOffset + typedArray.byteLength
  ) as ArrayBuffer;
}

const DEFAULT_IDLE_LOCK_MS = 10 * 60 * 1000; // Auto-lock unlocked vault after 10 minutes of inactivity
const MIN_ARGON2_ITERATIONS = 3;
const MIN_ARGON2_MEMORY_KB = 64 * 1024;

export class CredentialStorageService {
  private static activeKey: CryptoKey | null = null;
  private static listeners: Set<(key: CryptoKey | null) => void> = new Set();
  private static idleTimer: ReturnType<typeof setTimeout> | null = null;
  private static idleLockMs: number = DEFAULT_IDLE_LOCK_MS;

  private static clearIdleTimer(): void {
    if (this.idleTimer !== null) {
      clearTimeout(this.idleTimer);
      this.idleTimer = null;
    }
  }

  public static setIdleLockTimeout(ms: number): void {
    this.idleLockMs = Math.max(1000, ms);
    if (this.activeKey) {
      this.touchActivity();
    }
  }

  public static touchActivity(): void {
    if (!this.activeKey) return;
    this.clearIdleTimer();
    this.idleTimer = setTimeout(() => {
      this.lockVault();
    }, this.idleLockMs);
  }

  public static getActiveKey(): CryptoKey | null {
    if (this.activeKey) {
      this.touchActivity();
    }
    return this.activeKey;
  }

  public static subscribe(listener: (key: CryptoKey | null) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  public static notify(key: CryptoKey | null): void {
    this.activeKey = key;
    if (key) {
      this.touchActivity();
    } else {
      this.clearIdleTimer();
    }
    this.listeners.forEach((l) => l(key));
  }

  public static lockVault(): void {
    this.clearIdleTimer();
    this.notify(null);
  }

  /**
   * Derive a 256-bit CryptoKey using Argon2id key derivation.
   */
  private static async deriveKey(
    password: string,
    salt: Uint8Array,
    iterations: number = MIN_ARGON2_ITERATIONS,
    memorySize: number = MIN_ARGON2_MEMORY_KB
  ): Promise<CryptoKey> {
    const safeIterations = Math.max(MIN_ARGON2_ITERATIONS, iterations || MIN_ARGON2_ITERATIONS);
    const safeMemory = Math.max(MIN_ARGON2_MEMORY_KB, memorySize || MIN_ARGON2_MEMORY_KB);

    const rawKey = await argon2id({
      password,
      salt,
      parallelism: 1,
      iterations: safeIterations,
      memorySize: safeMemory,
      hashLength: 32, // 256 bits
      outputType: 'binary',
    });

    const key = await window.crypto.subtle.importKey(
      'raw',
      toArrayBuffer(rawKey),
      { name: 'AES-GCM' },
      false,
      ['encrypt', 'decrypt']
    );
    rawKey.fill(0);
    return key;
  }

  /**
   * Encrypt plaintext string using AES-256-GCM.
   */
  private static async encryptText(key: CryptoKey, plaintext: string): Promise<{ ciphertext: string; iv: string }> {
    const iv = window.crypto.getRandomValues(new Uint8Array(12));
    const encoded = new TextEncoder().encode(plaintext);
    
    const encryptedBuffer = await window.crypto.subtle.encrypt(
      { name: 'AES-GCM', iv: toArrayBuffer(iv) },
      key,
      encoded
    );

    return {
      ciphertext: uint8ArrayToBase64(new Uint8Array(encryptedBuffer)),
      iv: uint8ArrayToBase64(iv),
    };
  }

  /**
   * Decrypt AES-256-GCM ciphertext to plaintext string.
   */
  private static async decryptText(key: CryptoKey, ciphertextBase64: string, ivBase64: string): Promise<string> {
    const ciphertext = base64ToUint8Array(ciphertextBase64);
    const iv = base64ToUint8Array(ivBase64);

    const decryptedBuffer = await window.crypto.subtle.decrypt(
      { name: 'AES-GCM', iv: toArrayBuffer(iv) },
      key,
      toArrayBuffer(ciphertext)
    );

    return new TextDecoder().decode(decryptedBuffer);
  }

  /**
   * Check whether a vault has already been set up in localStorage.
   */
  public static hasVault(): boolean {
    return localStorage.getItem(STORAGE_KEY_META) !== null;
  }

  /**
   * Set up a new vault with the specified Master Password.
   */
  public static async setupVault(masterPassword: string): Promise<CryptoKey> {
    const salt = window.crypto.getRandomValues(new Uint8Array(16));
    const key = await this.deriveKey(masterPassword, salt);

    // Create encrypted verifier magic string
    const verifierEncrypted = await this.encryptText(key, VERIFIER_MAGIC);

    const metadata: VaultMetadata = {
      salt: uint8ArrayToBase64(salt),
      verifier: verifierEncrypted.ciphertext,
      verifierIv: verifierEncrypted.iv,
      iterations: 3,
      memorySize: 64 * 1024,
    };

    localStorage.setItem(STORAGE_KEY_META, JSON.stringify(metadata));

    // Initialize empty vault data
    await this.saveVault(key, { items: [], projects: [] });

    this.notify(key);
    return key;
  }

  /**
   * Unlock an existing vault with the Master Password.
   * Throws an error if password is wrong or vault is corrupted.
   */
  public static async unlockVault(masterPassword: string): Promise<CryptoKey> {
    const metaStr = localStorage.getItem(STORAGE_KEY_META);
    if (!metaStr) {
      throw new Error('No vault found. Please create a new Master Password.');
    }

    const metadata: VaultMetadata = JSON.parse(metaStr);
    const salt = base64ToUint8Array(metadata.salt);

    const key = await this.deriveKey(
      masterPassword,
      salt,
      metadata.iterations,
      metadata.memorySize
    );

    try {
      const decryptedMagic = await this.decryptText(key, metadata.verifier, metadata.verifierIv);
      if (decryptedMagic !== VERIFIER_MAGIC) {
        throw new Error('Invalid master password.');
      }
    } catch (err) {
      throw new Error('Invalid master password or corrupted vault.');
    }

    this.notify(key);
    return key;
  }

  /**
   * Load and decrypt full vault payload (items & projects) from localStorage.
   */
  public static async loadVault(key: CryptoKey): Promise<VaultPayload> {
    const dataStr = localStorage.getItem(STORAGE_KEY_DATA);
    if (!dataStr) {
      return { items: [], projects: [] };
    }

    try {
      const vaultData: EncryptedVaultData = JSON.parse(dataStr);
      const jsonText = await this.decryptText(key, vaultData.ciphertext, vaultData.iv);
      const parsed = JSON.parse(jsonText);

      if (Array.isArray(parsed)) {
        return { items: parsed as CredentialItem[], projects: [] };
      }

      return {
        items: parsed.items || [],
        projects: parsed.projects || [],
      };
    } catch (err) {
      console.error('Failed to decrypt vault:', err);
      throw new Error('Unable to decrypt vault contents.');
    }
  }

  /**
   * Encrypt and save full vault payload (items & projects) to localStorage.
   */
  public static async saveVault(key: CryptoKey, payload: VaultPayload): Promise<void> {
    const jsonText = JSON.stringify(payload);
    const encrypted = await this.encryptText(key, jsonText);

    const vaultData: EncryptedVaultData = {
      ciphertext: encrypted.ciphertext,
      iv: encrypted.iv,
    };

    localStorage.setItem(STORAGE_KEY_DATA, JSON.stringify(vaultData));
  }

  /**
   * Helper to load credentials array.
   */
  public static async loadCredentials(key: CryptoKey): Promise<CredentialItem[]> {
    const vault = await this.loadVault(key);
    return vault.items;
  }

  /**
   * Helper to save credentials array while keeping projects intact.
   */
  public static async saveCredentials(key: CryptoKey, items: CredentialItem[]): Promise<void> {
    const vault = await this.loadVault(key);
    vault.items = items;
    await this.saveVault(key, vault);
  }

  /**
   * Change the Master Password and re-encrypt the vault.
   */
  public static async changeMasterPassword(
    newMasterPassword: string,
    payload: VaultPayload
  ): Promise<CryptoKey> {
    const newSalt = window.crypto.getRandomValues(new Uint8Array(16));
    const newKey = await this.deriveKey(newMasterPassword, newSalt);

    const verifierEncrypted = await this.encryptText(newKey, VERIFIER_MAGIC);

    const metadata: VaultMetadata = {
      salt: uint8ArrayToBase64(newSalt),
      verifier: verifierEncrypted.ciphertext,
      verifierIv: verifierEncrypted.iv,
      iterations: 3,
      memorySize: 64 * 1024,
    };

    localStorage.setItem(STORAGE_KEY_META, JSON.stringify(metadata));
    await this.saveVault(newKey, payload);

    return newKey;
  }

  /**
   * Completely reset the local vault storage.
   */
  public static resetVault(): void {
    localStorage.removeItem(STORAGE_KEY_META);
    localStorage.removeItem(STORAGE_KEY_DATA);
  }
}
