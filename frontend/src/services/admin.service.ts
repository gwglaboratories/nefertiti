import type { AdminUser, InactivityLifecycleResult } from '../types/auth.types';
import { MlkemService } from './mlkem.service';

export class AdminService {
  /**
   * Fetch all registered users with inactivity tracking & role metadata over ML-KEM-768 encrypted WS.
   */
  static async listUsers(): Promise<AdminUser[]> {
    const wsResp = await MlkemService.sendEncryptedWsVaultSync({ action: 'admin_list_users' });
    const data = wsResp?.data ?? wsResp;
    if (data?.error) {
      throw new Error(data.error);
    }
    if (Array.isArray(data?.users)) {
      return data.users as AdminUser[];
    }
    throw new Error('Failed to fetch admin users list over ML-KEM encrypted channel');
  }

  /**
   * Delete user account permanently over ML-KEM-768 encrypted WS.
   */
  static async deleteUser(userId: string): Promise<void> {
    const wsResp = await MlkemService.sendEncryptedWsVaultSync({
      action: 'admin_delete_user',
      target_user_id: userId,
    });
    const data = wsResp?.data ?? wsResp;
    if (data?.error) {
      throw new Error(data.error);
    }
  }

  /**
   * Update user role (e.g., 'admin' | 'user') and admin privileges over ML-KEM-768 encrypted WS.
   */
  static async updateRole(userId: string, role: string, isAdmin: boolean): Promise<void> {
    const wsResp = await MlkemService.sendEncryptedWsVaultSync({
      action: 'admin_update_role',
      target_user_id: userId,
      role,
      is_admin: isAdmin,
    });
    const data = wsResp?.data ?? wsResp;
    if (data?.error) {
      throw new Error(data.error);
    }
  }

  /**
   * Reset user's idle time back to 0 days and clear warning level over ML-KEM-768 encrypted WS.
   */
  static async resetIdle(userId: string): Promise<void> {
    const wsResp = await MlkemService.sendEncryptedWsVaultSync({
      action: 'admin_reset_idle',
      target_user_id: userId,
    });
    const data = wsResp?.data ?? wsResp;
    if (data?.error) {
      throw new Error(data.error);
    }
  }

  /**
   * Trigger maintenance audit for inactivity lifecycle over ML-KEM-768 encrypted WS.
   */
  static async triggerInactivityCheck(): Promise<InactivityLifecycleResult> {
    const wsResp = await MlkemService.sendEncryptedWsVaultSync({
      action: 'admin_trigger_inactivity_check',
    });
    const data = wsResp?.data ?? wsResp;
    if (data?.error) {
      throw new Error(data.error);
    }
    if (data?.result) {
      return data.result as InactivityLifecycleResult;
    }
    throw new Error('Inactivity lifecycle execution failed over ML-KEM encrypted channel');
  }
}
