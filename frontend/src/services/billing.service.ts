import type {
  BillingBalance,
  BillingTransaction,
  EntitlementStatus,
  PolarCheckoutResponse,
  PolarPortalResponse,
} from '../types/auth.types';
import { MlkemService } from './mlkem.service';
import { VaultwardenSyncService } from './vaultwardenSync.service';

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

  static async getEntitlementStatus(): Promise<EntitlementStatus> {
    const wsData = await MlkemService.sendEncryptedWsVaultSync({ event: 'get_entitlement_status' });
    const data = wsData?.data ?? wsData;
    if (data && !data.error) {
      return data as EntitlementStatus;
    }
    throw new Error(data?.error || 'Failed to fetch subscription status over ML-KEM encrypted channel');
  }

  /** Stage 1: 1-click 14-day free trial (no card, no Polar call). Generates personal Product Key & saves in Vault. */
  static async activateNoCardTrial(): Promise<EntitlementStatus> {
    const wsData = await MlkemService.sendEncryptedWsVaultSync({ event: 'activate_nocard_trial' });
    const data = wsData?.data ?? wsData;
    if (data && !data.error) {
      // Best-effort refresh of local Vault cache so the new Product Key appears in Credentials immediately
      VaultwardenSyncService.pullVaultwardenToLocal().catch(() => {});
      return data as EntitlementStatus;
    }
    throw new Error(data?.error || 'Failed to activate 14-day no-card trial');
  }

  /** Stage 2 (allowTrial=true) or Early Upgrade from Stage 1 (allowTrial=false) via Polar checkout. */
  static async createPolarCheckout(allowTrial: boolean): Promise<PolarCheckoutResponse> {
    const successUrl = `${window.location.origin}/billing/success?checkout_id={CHECKOUT_ID}`;
    const wsData = await MlkemService.sendEncryptedWsVaultSync({
      event: 'create_polar_checkout',
      allow_trial: allowTrial,
      success_url: successUrl,
    });
    const data = wsData?.data ?? wsData;
    if (data && !data.error && data.checkout_url) {
      return data as PolarCheckoutResponse;
    }
    throw new Error(data?.error || 'Failed to initialize Polar checkout session');
  }

  /** Early Upgrade from Stage 2: ends card-on-file trial immediately and bills the card on file. */
  static async upgradeTrialEarly(): Promise<EntitlementStatus> {
    const wsData = await MlkemService.sendEncryptedWsVaultSync({ event: 'upgrade_trial_early' });
    const data = wsData?.data ?? wsData;
    if (data && !data.error) {
      return data as EntitlementStatus;
    }
    throw new Error(data?.error || 'Failed to upgrade trial early');
  }

  /** Syncs subscription status directly from Polar on return to /billing/success?checkout_id=... */
  static async syncPolarCheckout(checkoutId: string): Promise<EntitlementStatus> {
    const wsData = await MlkemService.sendEncryptedWsVaultSync({
      event: 'sync_polar_checkout',
      checkout_id: checkoutId,
    });
    const data = wsData?.data ?? wsData;
    if (data && !data.error) {
      VaultwardenSyncService.pullVaultwardenToLocal().catch(() => {});
      return data as EntitlementStatus;
    }
    throw new Error(data?.error || 'Failed to sync Polar checkout status');
  }

  /** Opens Polar hosted Customer Portal for card updates, invoices, and cancellations. */
  static async createPolarPortal(): Promise<PolarPortalResponse> {
    const wsData = await MlkemService.sendEncryptedWsVaultSync({ event: 'create_polar_portal' });
    const data = wsData?.data ?? wsData;
    if (data && !data.error && data.portal_url) {
      return data as PolarPortalResponse;
    }
    throw new Error(data?.error || 'Failed to open Polar Customer Portal');
  }

  /** Rotates the user's personal Product Key and updates their Vault. */
  static async rotateProductKey(): Promise<EntitlementStatus> {
    const wsData = await MlkemService.sendEncryptedWsVaultSync({ event: 'rotate_product_key' });
    const data = wsData?.data ?? wsData;
    if (data && !data.error) {
      VaultwardenSyncService.pullVaultwardenToLocal().catch(() => {});
      return data as EntitlementStatus;
    }
    throw new Error(data?.error || 'Failed to rotate Product Key');
  }
}
