import React, { useState } from 'react';
import { Link, useNavigate } from 'react-router-dom';
import { GitBranch, KeyRound, BellRing, Code2, ArrowRight } from 'lucide-react';
import { PublicLayout, GITHUB_URL } from './PublicLayout';
import { AuthService } from '../../services/auth.service';

export const ChatWithNefertiti: React.FC = () => {
  const navigate = useNavigate();
  const user = AuthService.getUser();
  const [code, setCode] = useState('');

  const submitCode = (e: React.FormEvent) => {
    e.preventDefault();
    if (code.trim()) navigate(`/register?code=${encodeURIComponent(code.trim())}`);
  };

  return (
    <PublicLayout title="Chat with Nefertiti" description="Get access to Nefertiti AI: early access codes, open beta waitlist, and closed beta testing.">
      <section className="pub-page-hero">
        <div className="pub-narrow">
          <span className="pub-eyebrow">Early alpha</span>
          <h1 className="pub-h1">Chat with <span className="pub-gradient-text">Nefertiti</span></h1>
          <p className="pub-lead">
            We are currently in our early alpha stage. When we have a hosted service this is where you will get access. Right now we have a few options for you.
          </p>
          {user && (
            <Link to="/dashboard" className="pub-btn pub-btn-primary" style={{ marginTop: '2rem' }} id="chat-dashboard">
              Go to your dashboard <ArrowRight size={18} />
            </Link>
          )}
        </div>
      </section>

      <section className="pub-section" style={{ paddingTop: 0 }}>
        <div className="pub-container pub-grid-2">
          <div className="pub-card pub-card-hover">
            <div className="pub-icon"><GitBranch size={24} /></div>
            <h2 className="pub-h3">Open source</h2>
            <p className="pub-text">
              All of our code is publicly available on our GitHub page. Feel free to take a look, download, and modify it as you like. Any feedback is always welcome and appreciated.
            </p>
            <a href={GITHUB_URL} target="_blank" rel="noopener noreferrer" className="pub-btn pub-btn-outline" id="chat-github"><GitBranch size={18} /> GitHub</a>
          </div>

          <div className="pub-card pub-card-hover">
            <div className="pub-icon"><KeyRound size={24} /></div>
            <h2 className="pub-h3">Have an early access code?</h2>
            <p className="pub-text">Enter it here to create your account.</p>
            <form onSubmit={submitCode} className="pub-inline-form">
              <input
                id="chat-access-code"
                className="pub-input"
                value={code}
                onChange={e => setCode(e.target.value)}
                placeholder="e.g. NEF-BETA-2026"
                aria-label="Early access code"
              />
              <button type="submit" className="pub-btn pub-btn-primary" disabled={!code.trim()} id="chat-access-submit">Enter my code</button>
            </form>
            <p className="pub-text" style={{ fontSize: '.85rem', marginTop: '1rem', marginBottom: 0 }}>
              Already have an account? <Link to="/login" style={{ color: 'var(--pub-accent)' }}>Sign in</Link>
            </p>
          </div>

          <div className="pub-card pub-card-hover">
            <div className="pub-icon"><BellRing size={24} /></div>
            <h2 className="pub-h3">Join the open beta waitlist</h2>
            <p className="pub-text">
              This is the best way to get notified when our consumer-facing product is ready. All waitlist members will get early access to our open beta stage. As always we prioritize your privacy. Just give us an email and something to call you — it doesn't have to be your real name.
            </p>
            <Link to="/open-beta-waitlist-signup" className="pub-btn pub-btn-primary" id="chat-open-beta">Join the waitlist</Link>
          </div>

          <div className="pub-card pub-card-hover">
            <div className="pub-icon"><Code2 size={24} /></div>
            <h2 className="pub-h3">Join closed beta testing</h2>
            <p className="pub-text">
              If you are a developer who wants to make a difference in the world, this is a fantastic place to do so. We need people willing to help refine our system so it's ready for the mass market. Our deal is simple: you get at-cost access to everything you help us build — for life.
            </p>
            <Link to="/closed-beta-waitlist-signup" className="pub-btn pub-btn-primary" id="chat-closed-beta">Apply for closed beta</Link>
          </div>
        </div>
      </section>
    </PublicLayout>
  );
};
