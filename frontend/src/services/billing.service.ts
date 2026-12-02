import type { BillingBalance, BillingTransaction } from '../types/auth.types';
import { AuthService } from './auth.service';
import { MlkemService } from './mlkem.service';

const API_URL = import.meta.env.VITE_API_URL ?? '';

export class BillingService {
  static async getBalance(): Promise<BillingBalance> {
    try {
      const wsData = await MlkemService.sendEncryptedWsVaultSync({ event: 'get_billing_balance' }).catch(() => null);
      if (wsData && wsData.data && !wsData.data.error) {
        return wsData.data as BillingBalance;
      }
    } catch (e) {
      console.warn('WebSocket billing balance fetch failed, using HTTP fallback', e);
    }

    const response = await fetch(`${API_URL}/api/billing/balance`, {
      headers: AuthService.getAuthHeaders()
    });
    if (!response.ok) throw new Error('Failed to fetch balance');
    return await response.json();
  }

  static async getHistory(): Promise<BillingTransaction[]> {
    try {
      const wsData = await MlkemService.sendEncryptedWsVaultSync({ event: 'get_billing_history' }).catch(() => null);
      if (wsData && wsData.data && Array.isArray(wsData.data)) {
        return wsData.data as BillingTransaction[];
      }
    } catch (e) {
      console.warn('WebSocket billing history fetch failed, using HTTP fallback', e);
    }

    const response = await fetch(`${API_URL}/api/billing/history`, {
      headers: AuthService.getAuthHeaders()
    });
    if (!response.ok) throw new Error('Failed to fetch history');
    return await response.json();
  }

  static async topup(amount: number, paymentMethod: string): Promise<void> {
    try {
      const wsData = await MlkemService.sendEncryptedWsVaultSync({
        event: 'topup_billing',
        amount,
        payment_method: paymentMethod
      }).catch(() => null);
      if (wsData && wsData.data && !wsData.data.error) {
        return;
      }
    } catch (e) {
      console.warn('WebSocket billing topup failed, using HTTP fallback', e);
    }

    const response = await fetch(`${API_URL}/api/billing/topup`, {
      method: 'POST',
      headers: AuthService.getAuthHeaders(),
      body: JSON.stringify({ amount, payment_method: paymentMethod })
    });
    if (!response.ok) throw new Error('Topup failed');
  }
}

