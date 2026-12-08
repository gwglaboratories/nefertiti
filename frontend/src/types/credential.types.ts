export type CredentialType = 'site' | 'api_key';

export interface Project {
  id: string;
  name: string;
  description?: string;
  credentialIds: string[]; // List of assigned CredentialItem IDs
  color?: string; // Optional badge color
  createdAt: number;
  updatedAt: number;
}

export interface CredentialItem {
  id: string;
  type: CredentialType;
  title: string;
  category: string;
  projectId?: string; // Associated main project ID
  websiteUrl?: string;
  username?: string;
  password?: string;
  apiKey?: string;
  apiSecret?: string;
  customFields?: Record<string, string>;
  notes?: string;
  createdAt: number;
  updatedAt: number;
}

export interface VaultPayload {
  items: CredentialItem[];
  projects: Project[];
}

export interface VaultMetadata {
  salt: string; // Base64 encoded 16-byte salt
  verifier: string; // Base64 encrypted magic string
  verifierIv: string; // Base64 12-byte IV for verifier
  iterations?: number;
  memorySize?: number;
}

export interface EncryptedVaultData {
  ciphertext: string; // Base64 ciphertext of JSON.stringify(VaultPayload)
  iv: string; // Base64 12-byte IV
}
