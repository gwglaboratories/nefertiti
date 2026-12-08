/**
 * Beta signup submissions.
 *
 * The original Zoho Sites forms are Zoho CRM web forms:
 *   - Closed beta  -> CRM module "Leads"    (formid 7505999000000741009)
 *   - Open beta    -> CRM module "Contacts" (formid 7505999000000741001)
 *
 * Submissions are saved to Postgres (table `beta_waitlist`) via POST /api/public/beta-signup
 * and automatically synced to Zoho Campaigns server-side via OAuth refresh token.
 */
export type BetaKind = 'open' | 'closed';

export interface BetaSignupPayload {
  kind: BetaKind;
  nickname: string;
  email: string;
  firstName?: string;
  lastName?: string;
  github?: string;
  experience?: string;
  interests?: string;
  agreeToTerms?: boolean;
}

const API_URL = import.meta.env.VITE_API_URL ?? '';

export const BetaSignupService = {
  async submit(payload: BetaSignupPayload & { website?: string }): Promise<void> {
    const res = await fetch(`${API_URL}/api/public/beta-signup`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        kind: payload.kind,
        nickname: payload.nickname,
        email: payload.email,
        first_name: payload.firstName,
        last_name: payload.lastName,
        github: payload.github,
        experience: payload.experience,
        interests: payload.interests,
        agree_to_terms: payload.agreeToTerms,
        website: payload.website,
      }),
    });
    if (!res.ok) {
      const data = await res.json().catch(() => ({}));
      throw new Error(data.error || 'Something went wrong. Please try again.');
    }
  },
};
