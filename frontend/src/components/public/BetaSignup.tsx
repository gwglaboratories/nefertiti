import React, { useState } from 'react';
import { Link } from 'react-router-dom';
import { CheckCircle2, AlertCircle, BellRing, Code2, Loader2 } from 'lucide-react';
import { PublicLayout } from './PublicLayout';
import { BetaSignupService, type BetaKind } from '../../services/betaSignup.service';

const copy: Record<BetaKind, { title: string; eyebrow: string; lead: string; perks: string[] }> = {
  open: {
    title: 'Open Beta Waitlist',
    eyebrow: 'Get notified',
    lead: "Just give us an email and something to call you — it doesn't have to be your real name. We'll let you know when we have something for you to try out.",
    perks: [
      'Early access to the open beta stage',
      'Only an email and a nickname required',
      'No spam, no selling your data — ever',
    ],
  },
  closed: {
    title: 'Closed Beta Testing',
    eyebrow: 'For developers',
    lead: 'Help us refine Nefertiti so it is ready for the mass market. In exchange, you get at-cost access to everything you help us build — for life.',
    perks: [
      'Lifetime at-cost access to what you help build',
      'Direct line to the core team',
      'Shape an open, community-owned AI platform',
    ],
  },
};

export const BetaSignup: React.FC<{ kind: BetaKind }> = ({ kind }) => {
  const [form, setForm] = useState({ nickname: '', email: '', firstName: '', lastName: '', github: '', experience: '', interests: '', agree: false });
  const [state, setState] = useState<'idle' | 'sending' | 'done' | 'error'>('idle');
  const [error, setError] = useState('');

  const c = copy[kind];
  const isClosed = kind === 'closed';

  const set = (k: keyof typeof form) => (e: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement>) =>
    setForm(f => ({ ...f, [k]: e.target.type === 'checkbox' ? (e.target as HTMLInputElement).checked : e.target.value }));

  const [honeypot, setHoneypot] = useState('');

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    setState('sending');
    setError('');
    try {
      await BetaSignupService.submit({
        kind,
        nickname: form.nickname.trim(),
        email: form.email.trim(),
        ...(isClosed && {
          firstName: form.firstName.trim(),
          lastName: form.lastName.trim(),
          github: form.github.trim(),
          experience: form.experience,
          interests: form.interests.trim(),
          agreeToTerms: form.agree,
        }),
        website: honeypot,
      });
      setState('done');
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Something went wrong. Please try again.');
      setState('error');
    }
  };

  return (
    <PublicLayout title={c.title} description={c.lead} noIndex>
      <section className="pub-page-hero" style={{ paddingBottom: '2.5rem' }}>
        <div className="pub-narrow">
          <span className="pub-eyebrow">{isClosed ? <Code2 size={14} /> : <BellRing size={14} />} {c.eyebrow}</span>
          <h1 className="pub-h1">{c.title}</h1>
        </div>
      </section>

      <section className="pub-section" style={{ paddingTop: 0 }}>
        <div className="pub-container pub-grid-2" style={{ alignItems: 'start' }}>
          <div>
            <p className="pub-text" style={{ fontSize: '1.15rem' }}>{c.lead}</p>
            <ul className="pub-perks">
              {c.perks.map(p => <li key={p}><CheckCircle2 size={18} />{p}</li>)}
            </ul>
            <p className="pub-text" style={{ marginTop: '2rem', fontSize: '.9rem' }}>
              {isClosed
                ? <>Not a developer? <Link to="/open-beta-waitlist-signup" style={{ color: 'var(--pub-accent)' }}>Join the open beta waitlist</Link> instead.</>
                : <>Are you a developer? <Link to="/closed-beta-waitlist-signup" style={{ color: 'var(--pub-accent)' }}>Apply for closed beta testing</Link>.</>}
            </p>
          </div>

          <div className="pub-card">
            {state === 'done' ? (
              <div style={{ textAlign: 'center', padding: '2rem 0' }}>
                <div className="pub-icon" style={{ margin: '0 auto 1.25rem' }}><CheckCircle2 size={26} /></div>
                <h2 className="pub-h3">You're on the list!</h2>
                <p className="pub-text">Thanks{form.nickname ? `, ${form.nickname}` : ''}. We'll reach out at <strong style={{ color: '#fff' }}>{form.email}</strong> when there's something to try.</p>
                <Link to="/" className="pub-btn pub-btn-ghost pub-btn-sm" id="beta-back-home">Back to home</Link>
              </div>
            ) : (
              <form className="pub-form" onSubmit={submit} id={`beta-form-${kind}`}>
                <input type="text" name="website" tabIndex={-1} autoComplete="off" aria-hidden="true" value={honeypot} onChange={e => setHoneypot(e.target.value)} style={{ position: 'absolute', left: '-9999px', opacity: 0 }} />
                {isClosed && (
                  <div className="pub-grid-2" style={{ gap: '1rem' }}>
                    <div className="pub-field">
                      <label htmlFor="beta-first">First name<span className="req">*</span></label>
                      <input id="beta-first" className="pub-input" required value={form.firstName} onChange={set('firstName')} />
                    </div>
                    <div className="pub-field">
                      <label htmlFor="beta-last">Last name<span className="req">*</span></label>
                      <input id="beta-last" className="pub-input" required value={form.lastName} onChange={set('lastName')} />
                    </div>
                  </div>
                )}
                <div className="pub-field">
                  <label htmlFor="beta-nickname">{isClosed ? 'Preferred name / handle' : 'What should we call you?'}<span className="req">*</span></label>
                  <input id="beta-nickname" className="pub-input" required value={form.nickname} onChange={set('nickname')} placeholder="Doesn't have to be your real name" />
                </div>
                <div className="pub-field">
                  <label htmlFor="beta-email">Email<span className="req">*</span></label>
                  <input id="beta-email" type="email" className="pub-input" required value={form.email} onChange={set('email')} placeholder="you@example.com" />
                </div>
                {isClosed && (
                  <>
                    <div className="pub-field">
                      <label htmlFor="beta-github">GitHub profile</label>
                      <input id="beta-github" className="pub-input" value={form.github} onChange={set('github')} placeholder="https://github.com/username" />
                    </div>
                    <div className="pub-field">
                      <label htmlFor="beta-experience">Experience level<span className="req">*</span></label>
                      <select id="beta-experience" className="pub-select" required value={form.experience} onChange={set('experience')}>
                        <option value="">Select…</option>
                        <option>Hobbyist</option>
                        <option>Junior (0–2 yrs)</option>
                        <option>Mid-level (2–5 yrs)</option>
                        <option>Senior (5+ yrs)</option>
                      </select>
                    </div>
                    <div className="pub-field">
                      <label htmlFor="beta-interests">What would you like to help with?</label>
                      <textarea id="beta-interests" className="pub-textarea" value={form.interests} onChange={set('interests')} placeholder="Agents, security, voice, UX, robotics…" />
                    </div>
                    <label className="pub-check">
                      <input type="checkbox" id="beta-agree" required checked={form.agree} onChange={set('agree')} />
                      <span>I have read and agree to the Community Developer Agreement.</span>
                    </label>
                  </>
                )}
                {state === 'error' && <div className="pub-alert pub-alert-err"><AlertCircle size={18} />{error}</div>}
                <button type="submit" className="pub-btn pub-btn-primary" disabled={state === 'sending'} id="beta-submit">
                  {state === 'sending' ? <><Loader2 size={18} className="animate-spin" /> Submitting…</> : isClosed ? 'Apply for closed beta' : 'Join the waitlist'}
                </button>
                <p className="pub-text" style={{ fontSize: '.8rem', margin: 0, textAlign: 'center' }}>
                  We respect your privacy. See our <Link to="/privacy-policy" style={{ color: 'var(--pub-accent)' }}>Privacy Policy</Link>.
                </p>
              </form>
            )}
          </div>
        </div>
      </section>
    </PublicLayout>
  );
};
