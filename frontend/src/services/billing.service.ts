import type { BillingBalance, BillingTransaction } from '../types/auth.types';
import { MlkemService } from './mlkem.service';

export class BillingService {
  static async getBalance(): Promise<BillingBalance> {
    const wsData = await MlkemService.sendEncryptedWsVaultSync({ event: 'get_billing_balance' });
    const data = wsData?.data ?? wsData;
    if (data && !data.error) {
      return data as BillingBalance;
    }
    throw new Error(data?.error || 'Failed to fetch balance over ML-KEM encrypted channel');
  }

  static async getHistory(): Promise<BillingTransaction[]> {
    const wsData = await MlkemService.sendEncryptedWsVaultSync({ event: 'get_billing_history' });
    const data = wsData?.data ?? wsData;
    if (Array.isArray(data)) {
      return data as BillingTransaction[];
    }
    throw new Error(data?.error || 'Failed to fetch billing history over ML-KEM encrypted channel');
  }

  static async topup(amount: number, paymentMethod: string): Promise<void> {
    const wsData = await MlkemService.sendEncryptedWsVaultSync({
      event: 'topup_billing',
      amount,
      payment_method: paymentMethod
    });
    const data = wsData?.data ?? wsData;
    if (data && !data.error) {
      return;
    }
    throw new Error(data?.error || 'Topup failed over ML-KEM encrypted channel');
  }
}

