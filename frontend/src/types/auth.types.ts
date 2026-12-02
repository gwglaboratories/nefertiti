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
