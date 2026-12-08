import type { AdminUser, InactivityLifecycleResult } from '../types/auth.types';
import { AuthService } from './auth.service';
import { MlkemService } from './mlkem.service';

const API_URL = import.meta.env.VITE_API_URL ?? '';

export class AdminService {
  /**
   * Fetch all registered users with inactivity tracking & role metadata.
   */
  static async listUsers(): Promise<AdminUser[]> {
    try {
      const resp = await fetch(`${API_URL}/api/admin/users`, {
        method: 'GET',
        headers: AuthService.getAuthHeaders(),
      });
      if (resp.ok) {
        const data = await resp.json();
        return (data.users || []) as AdminUser[];
      }
    } catch (e) {
      console.warn('REST /api/admin/users failed, trying ML-KEM WS fallback...', e);
    }

    // Fallback over ML-KEM WebSocket
    const wsResp = await MlkemService.sendEncryptedWsVaultSync({ action: 'admin_list_users' });
    if (wsResp?.users) {
      return wsResp.users as AdminUser[];
    }
    throw new Error(wsResp?.error || 'Failed to fetch admin users list');
  }

  /**
   * Delete user account permanently (purges credentials, billing, projects, user row).
   */
  static async deleteUser(userId: string): Promise<void> {
    try {
      const resp = await fetch(`${API_URL}/api/admin/users/${encodeURIComponent(userId)}`, {
        method: 'DELETE',
        headers: AuthService.getAuthHeaders(),
      });
      if (resp.ok) {
        return;
      }
      const err = await resp.json().catch(() => ({}));
      throw new Error(err.error || 'Failed to delete user account');
    } catch (e: any) {
      if (e?.message && !e.message.includes('fetch')) {
        throw e;
      }
      console.warn('REST delete user failed, trying ML-KEM WS fallback...', e);
      const wsResp = await MlkemService.sendEncryptedWsVaultSync({
        action: 'admin_delete_user',
        target_user_id: userId,
      });
      if (wsResp?.error) {
        throw new Error(wsResp.error);
      }
    }
  }

  /**
   * Update user role (e.g., 'admin' | 'user') and admin privileges.
   */
  static async updateRole(userId: string, role: string, isAdmin: boolean): Promise<void> {
    try {
      const resp = await fetch(`${API_URL}/api/admin/users/${encodeURIComponent(userId)}/role`, {
        method: 'POST',
        headers: AuthService.getAuthHeaders(),
        body: JSON.stringify({ role, is_admin: isAdmin }),
      });
      if (resp.ok) {
        return;
      }
      const err = await resp.json().catch(() => ({}));
      throw new Error(err.error || 'Failed to update user role');
    } catch (e: any) {
      if (e?.message && !e.message.includes('fetch')) {
        throw e;
      }
      console.warn('REST update role failed, trying ML-KEM WS fallback...', e);
      const wsResp = await MlkemService.sendEncryptedWsVaultSync({
        action: 'admin_update_role',
        target_user_id: userId,
        role,
        is_admin: isAdmin,
      });
      if (wsResp?.error) {
        throw new Error(wsResp.error);
      }
    }
  }

  /**
   * Reset user's idle time back to 0 days and clear warning level.
   */
  static async resetIdle(userId: string): Promise<void> {
    try {
      const resp = await fetch(`${API_URL}/api/admin/users/${encodeURIComponent(userId)}/reset-idle`, {
        method: 'POST',
        headers: AuthService.getAuthHeaders(),
      });
      if (resp.ok) {
        return;
      }
      const err = await resp.json().catch(() => ({}));
      throw new Error(err.error || 'Failed to reset user idle time');
    } catch (e: any) {
      if (e?.message && !e.message.includes('fetch')) {
        throw e;
      }
      console.warn('REST reset idle failed, trying ML-KEM WS fallback...', e);
      const wsResp = await MlkemService.sendEncryptedWsVaultSync({
        action: 'admin_reset_idle',
        target_user_id: userId,
      });
      if (wsResp?.error) {
        throw new Error(wsResp.error);
      }
    }
  }

  /**
   * Trigger maintenance audit for inactivity lifecycle (warnings at 90/120/150/170/175d, purge >=180d).
   */
  static async triggerInactivityCheck(): Promise<InactivityLifecycleResult> {
    try {
      const resp = await fetch(`${API_URL}/api/admin/maintenance/check-inactivity`, {
        method: 'POST',
        headers: AuthService.getAuthHeaders(),
      });
      if (resp.ok) {
        return (await resp.json()) as InactivityLifecycleResult;
      }
      const err = await resp.json().catch(() => ({}));
      throw new Error(err.error || 'Inactivity check failed');
    } catch (e: any) {
      if (e?.message && !e.message.includes('fetch')) {
        throw e;
      }
      console.warn('REST trigger check failed, trying ML-KEM WS fallback...', e);
      const wsResp = await MlkemService.sendEncryptedWsVaultSync({
        action: 'admin_trigger_inactivity_check',
      });
      if (wsResp?.result) {
        return wsResp.result as InactivityLifecycleResult;
      }
      throw new Error(wsResp?.error || 'Inactivity lifecycle execution failed');
    }
  }
}
