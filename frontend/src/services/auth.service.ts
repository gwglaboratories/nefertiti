import type { AuthResponse, User, RegisterResponse } from '../types/auth.types';
import { MlkemService, MlkemApiError } from './mlkem.service';
import { CredentialStorageService } from './credentialStorage.service';
import { clearSensitiveBrowserStorage } from '../utils/security';

export interface RegistrationConsent {
  age_confirmed: boolean;
  accepted_privacy_policy: boolean;
  accepted_terms: boolean;
}

const API_URL = import.meta.env.VITE_API_URL ?? '';

export class AuthService {
  static setToken(token: string) {
    // Store JWT in tab-scoped sessionStorage (cleared when tab closes) instead of persistent localStorage
    sessionStorage.setItem('hive_token', token);
    sessionStorage.setItem('token', token);
    try {
      localStorage.removeItem('hive_token');
      localStorage.removeItem('token');
    } catch {}
  }

  static getToken(): string | null {
    const sessionToken = sessionStorage.getItem('hive_token') || sessionStorage.getItem('token');
    if (sessionToken) {
      return sessionToken;
    }
    // Scrub any legacy persistent token from localStorage
    try {
      localStorage.removeItem('hive_token');
      localStorage.removeItem('token');
    } catch {}
    return null;
  }

  static getAuthHeaders(): HeadersInit {
    const token = this.getToken();
    return {
      'Content-Type': 'application/json',
      ...(token ? { 'Authorization': `Bearer ${token}` } : {})
    };
  }

  static setUser(user: User) {
    sessionStorage.setItem('hive_user', JSON.stringify(user));
    try {
      localStorage.removeItem('hive_user');
    } catch {}
  }

  static getUser(): User | null {
    const userStr = sessionStorage.getItem('hive_user');
    if (!userStr) {
      try {
        localStorage.removeItem('hive_user');
      } catch {}
      return null;
    }
    try {
      const parsed = JSON.parse(userStr);
      return parsed && typeof parsed === 'object' ? (parsed as User) : null;
    } catch {
      sessionStorage.removeItem('hive_user');
      return null;
    }
  }

  static logout() {
    CredentialStorageService.lockVault();
    MlkemService.clearSession();
    clearSensitiveBrowserStorage();
  }

  static async register(
    username: string,
    email: string,
    password: string,
    fullName?: string,
    invitationCode?: string,
    consent?: RegistrationConsent
  ): Promise<RegisterResponse> {
    try {
      const data: any = await MlkemService.sendEncryptedApiRequest('/api/auth/register', {
        username,
        email,
        password,
        full_name: fullName,
        invitation_code: invitationCode || undefined,
        age_confirmed: consent?.age_confirmed ?? false,
        accepted_privacy_policy: consent?.accepted_privacy_policy ?? false,
        accepted_terms: consent?.accepted_terms ?? false,
      });

      if (data.verification_required) {
        return data as RegisterResponse;
      }
      return { user: data as User };
    } catch (err) {
      if (err instanceof MlkemApiError) {
        throw new Error(err.message || 'Registration failed.');
      }
      throw new Error(err instanceof Error ? err.message : 'Encrypted registration failed.');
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
      if (err instanceof MlkemApiError) {
        throw new Error(err.message || 'Login failed. Invalid username or password.');
      }
      throw new Error(err instanceof Error ? err.message : 'Encrypted login failed.');
    }
  }

  static async googleLogin(
    credential: string,
    invitationCode?: string,
    consent?: RegistrationConsent
  ): Promise<AuthResponse> {
    try {
      const data: AuthResponse = await MlkemService.sendEncryptedApiRequest('/api/auth/google', {
        credential,
        invitation_code: invitationCode || undefined,
        age_confirmed: consent?.age_confirmed ?? false,
        accepted_privacy_policy: consent?.accepted_privacy_policy ?? false,
        accepted_terms: consent?.accepted_terms ?? false,
      });

      if (!data.token) {
        throw new Error('Google authentication unsuccessful: missing token.');
      }

      this.setToken(data.token);
      this.setUser(data.user);

      return data;
    } catch (err) {
      if (err instanceof MlkemApiError) {
        const errData = err.data || {};
        if (errData.error === 'invitation_required') {
          const inviteErr = new Error(errData.message || 'Beta invitation code required for Google signup.');
          (inviteErr as any).invitationRequired = true;
          (inviteErr as any).consentRequired = Boolean(errData.consent_required);
          throw inviteErr;
        }
        if (errData.error === 'consent_required') {
          const consentErr = new Error(
            errData.message || 'You must confirm that you are 18+ and accept our Privacy Policy and Terms of Service.'
          );
          (consentErr as any).consentRequired = true;
          throw consentErr;
        }
        throw new Error(errData.error || err.message || 'Google login failed.');
      }
      throw new Error(err instanceof Error ? err.message : 'Encrypted Google login failed.');
    }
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
