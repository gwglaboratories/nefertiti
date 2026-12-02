import type { AuthResponse, User, RegisterResponse } from '../types/auth.types';
import { MlkemService, MlkemApiError } from './mlkem.service';
import { CredentialStorageService } from './credentialStorage.service';
import { clearSensitiveBrowserStorage } from '../utils/security';

const API_URL = import.meta.env.VITE_API_URL ?? '';

export class AuthService {
  static setToken(token: string) {
    localStorage.setItem('hive_token', token);
    localStorage.setItem('token', token);
  }

  static getToken(): string | null {
    return localStorage.getItem('hive_token') || localStorage.getItem('token');
  }

  static getAuthHeaders(): HeadersInit {
    const token = this.getToken();
    return {
      'Content-Type': 'application/json',
      ...(token ? { 'Authorization': `Bearer ${token}` } : {})
    };
  }

  static setUser(user: User) {
    localStorage.setItem('hive_user', JSON.stringify(user));
  }

  static getUser(): User | null {
    const userStr = localStorage.getItem('hive_user');
    if (!userStr) return null;
    try {
      const parsed = JSON.parse(userStr);
      return parsed && typeof parsed === 'object' ? (parsed as User) : null;
    } catch {
      localStorage.removeItem('hive_user');
      return null;
    }
  }

  static logout() {
    CredentialStorageService.lockVault();
    MlkemService.clearSession();
    clearSensitiveBrowserStorage();
  }

  static async register(username: string, email: string, password: string, fullName?: string, invitationCode?: string): Promise<RegisterResponse> {
    try {
      const data: any = await MlkemService.sendEncryptedApiRequest('/api/auth/register', {
        username,
        email,
        password,
        full_name: fullName,
        invitation_code: invitationCode || undefined,
      });

      if (data.verification_required) {
        return data as RegisterResponse;
      }
      return { user: data as User };
    } catch (err) {
      // Do not silently downgrade/re-submit plaintext credentials on application-level auth errors (4xx)
      if (err instanceof MlkemApiError && err.isApplicationError) {
        throw new Error(err.message || 'Registration failed.');
      }

      const response = await fetch(`${API_URL}/api/auth/register`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ username, email, password, full_name: fullName, invitation_code: invitationCode || undefined })
      });

      if (!response.ok) {
        const errData = await response.json().catch(() => ({}));
        throw new Error(errData.error || 'Registration failed.');
      }

      const data: any = await response.json();
      if (data.verification_required) {
        return data as RegisterResponse;
      }
      return { user: data as User };
    }
  }

  static async login(username: string, password: string): Promise<AuthResponse> {
    try {
      const data: AuthResponse = await MlkemService.sendEncryptedApiRequest('/api/auth/login', {
        username,
        password,
      });

      if (!data.token) {
        throw new Error('Login unsuccessful: missing token.');
      }

      this.setToken(data.token);
      this.setUser(data.user);

      return data;
    } catch (err) {
      // Do not silently downgrade/re-submit plaintext credentials on application-level auth errors (4xx)
      if (err instanceof MlkemApiError && err.isApplicationError) {
        throw new Error(err.message || 'Login failed. Invalid username or password.');
      }

      const response = await fetch(`${API_URL}/api/auth/login`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ username, password })
      });

      if (!response.ok) {
        const errData = await response.json().catch(() => ({}));
        throw new Error(errData.error || 'Login failed. Invalid username or password.');
      }

      const data: AuthResponse = await response.json();
      if (!data.token) {
        throw new Error('Login unsuccessful: missing token.');
      }

      this.setToken(data.token);
      this.setUser(data.user);

      return data;
    }
  }

  static async googleLogin(credential: string, invitationCode?: string): Promise<AuthResponse> {
    const response = await fetch(`${API_URL}/api/auth/google`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ credential, invitation_code: invitationCode || undefined })
    });
    
    if (!response.ok) {
      const errData = await response.json().catch(() => ({}));
      if (errData.error === 'invitation_required') {
        const err = new Error(errData.message || 'Beta invitation code required for Google signup.');
        (err as any).invitationRequired = true;
        throw err;
      }
      throw new Error(errData.error || 'Google login failed.');
    }
    
    const data: AuthResponse = await response.json();
    if (!data.token) {
      throw new Error('Google authentication unsuccessful: missing token.');
    }
    
    this.setToken(data.token);
    this.setUser(data.user);
    
    return data;
  }

  static async getInvitationCode(): Promise<{ code: string | null; is_used: boolean; beta_active: boolean }> {
    try {
      const res = await fetch(`${API_URL}/api/auth/invitation`, {
        headers: this.getAuthHeaders()
      });
      if (res.ok) return await res.json();
    } catch (e) {}
    return { code: null, is_used: false, beta_active: false };
  }

  static async getGoogleConfig(): Promise<{ google_client_id: string; google_redirect_uri: string; google_auth_url?: string }> {
    try {
      const res = await fetch(`${API_URL}/api/auth/google/config`);
      if (res.ok) {
        return await res.json();
      }
    } catch (e) {}
    return {
      google_client_id: import.meta.env.VITE_GOOGLE_CLIENT_ID || '',
      google_redirect_uri: import.meta.env.VITE_GOOGLE_REDIRECT_URI || `${window.location.origin}/api/auth/callback/google`
    };
  }

  static async getProfile(): Promise<User> {
    const token = this.getToken();
    if (!token) {
      const localUser = this.getUser();
      if (localUser) return localUser;
      throw new Error('Unauthorized');
    }

    try {
      const wsData = await MlkemService.sendEncryptedWsVaultSync({ event: 'get_profile' });
      if (wsData && wsData.data && !wsData.data.error) {
        const user: User = wsData.data;
        this.setUser(user);
        return user;
      }
      if (wsData?.data?.error) {
        throw new Error(wsData.data.error);
      }
    } catch (e: any) {
      console.error('[ML-KEM] Failed to load profile over encrypted channel:', e);
      const localUser = this.getUser();
      if (localUser) return localUser;
      throw new Error(e.message || 'Failed to load profile');
    }

    const localUser = this.getUser();
    if (localUser) return localUser;
    throw new Error('Failed to load profile');
  }

  static async updateProfile(data: { full_name?: string; bio?: string; avatar_url?: string }): Promise<User> {
    const wsData = await MlkemService.sendEncryptedWsVaultSync({ event: 'update_profile', ...data });
    if (wsData && wsData.data && !wsData.data.error) {
      const updatedUser: User = wsData.data;
      this.setUser(updatedUser);
      return updatedUser;
    }

    throw new Error(wsData?.data?.error || 'Failed to update profile');
  }

  static async deleteAccount(): Promise<void> {
    const wsData = await MlkemService.sendEncryptedWsVaultSync({ event: 'delete_account' });
    if (wsData && wsData.data && !wsData.data.error) {
      this.logout();
      try { localStorage.clear(); } catch (_) {}
      try { sessionStorage.clear(); } catch (_) {}
      return;
    }

    throw new Error(wsData?.data?.error || 'Failed to delete account');
  }
}
