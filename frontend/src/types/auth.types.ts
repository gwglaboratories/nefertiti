export interface User {
  id: string;
  username: string;
  email: string;
  full_name?: string;
  avatar_url?: string;
  bio?: string;
  created_at: number;
  updated_at?: number;
  is_verified?: boolean;
  role?: string;
  is_admin?: boolean;
  last_active_at?: number;
  inactivity_warning_level?: number;
}

export interface AdminUser {
  id: string;
  username: string;
  email: string;
  full_name?: string;
  avatar_url?: string;
  created_at: number;
  updated_at?: number;
  is_verified: boolean;
  role: string;
  is_admin: boolean;
  last_active_at: number;
  idle_days: number;
  inactivity_warning_level: number;
  warning_status: string;
  days_until_deletion: number;
}

export interface InactivityLifecycleResult {
  checked_count: number;
  warnings_sent_90: number;
  warnings_sent_120: number;
  warnings_sent_150: number;
  warnings_sent_170: number;
  warnings_sent_175: number;
  accounts_deleted: number;
  details: string[];
}

export interface RegisterResponse {
  user?: User;
  message?: string;
  verification_required?: boolean;
  verification_link?: string;
}

export interface AuthResponse {
  token: string;
  user: User;
}

export interface BillingBalance {
  user_id: string;
  balance: number;
  currency: string;
  updated_at: number;
}

export interface BillingTransaction {
  id: string;
  user_id: string;
  amount: number;
  transaction_type: 'TOPUP' | 'USAGE' | 'REFUND';
  description?: string;
  created_at: number;
}

export type EntitlementState =
  | 'none'
  | 'trial_nocard'
  | 'trial_card'
  | 'active_paid'
  | 'past_due'
  | 'expired'
  | 'revoked';

export interface EntitlementStatus {
  user_id: string;
  entitlement_state: EntitlementState;
  stored_state: string;
  hosted_access_allowed: boolean;
  commercial_use_allowed: boolean;
  has_paid_order: boolean;
  polar_status?: string | null;
  has_polar_subscription: boolean;
  trial_started_at?: number | null;
  trial_ends_at?: number | null;
  current_period_end?: number | null;
  days_remaining?: number | null;
  has_product_key: boolean;
  product_key_prefix?: string | null;
  product_key?: string | null;
  stage1_eligible: boolean;
  polar_configured: boolean;
  plan_name: string;
  plan_price_usd: number;
  updated_at: number;
}

export interface PolarCheckoutResponse {
  checkout_id: string;
  checkout_url: string;
  allow_trial: boolean;
  is_payment_required: boolean;
}

export interface PolarPortalResponse {
  portal_url: string;
}
