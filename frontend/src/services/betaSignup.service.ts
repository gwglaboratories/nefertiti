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
import { MlkemService, MlkemApiError } from './mlkem.service';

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

export const BetaSignupService = {
  async submit(payload: BetaSignupPayload & { website?: string }): Promise<void> {
    try {
      await MlkemService.sendEncryptedApiRequest('/api/public/beta-signup', {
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
      });
    } catch (err: any) {
      if (err instanceof MlkemApiError) {
        throw new Error(err.message || 'Something went wrong. Please try again.');
      }
      throw new Error(err instanceof Error ? err.message : 'Something went wrong. Please try again.');
    }
  },
};
