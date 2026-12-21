/**
 * Frontend feature flags (set in frontend/.env, rebuild required).
 *
 * VITE_ENABLE_AUTH          show Sign in / Register links on the public site (default: true)
 * VITE_ENABLE_REGISTRATION  allow new accounts via /register (default: true)
 * VITE_BETA_INVITATION_ONLY registration requires an invitation code (default: false).
 *                           Must mirror BETA_INVITATION_ONLY on the backend.
 */
const flag = (value: string | undefined, fallback: boolean): boolean =>
  value === undefined || value === '' ? fallback : value.toLowerCase() === 'true';

export const FEATURES = {
  auth: flag(import.meta.env.VITE_ENABLE_AUTH, true),
  registration: flag(import.meta.env.VITE_ENABLE_REGISTRATION, true),
  invitationOnly: flag(import.meta.env.VITE_BETA_INVITATION_ONLY, false),
};
