import React, { useEffect, useState } from 'react';
import { Link, NavLink, useLocation } from 'react-router-dom';
import { Menu, X } from 'lucide-react';
import '../../styles/public.css';
import { FEATURES } from '../../config/features';

export const GITHUB_URL = 'https://github.com';
export const CONTACT_EMAIL = 'support@gwglaboratories.com';

interface Props {
  title: string;
  description?: string;
  children: React.ReactNode;
}

/** Shared header/footer shell for all public (non-authenticated) pages. */
export const PublicLayout: React.FC<Props> = ({ title, description, children }) => {
  const [open, setOpen] = useState(false);
  const { pathname } = useLocation();

  useEffect(() => {
    document.title = `${title} | Nefertiti`;
    if (description) {
      let meta = document.querySelector('meta[name="description"]');
      if (!meta) {
        meta = document.createElement('meta');
        meta.setAttribute('name', 'description');
        document.head.appendChild(meta);
      }
      meta.setAttribute('content', description);
    }
    window.scrollTo(0, 0);
    setOpen(false);
  }, [title, description, pathname]);

  const linkCls = ({ isActive }: { isActive: boolean }) => `pub-link${isActive ? ' active' : ''}`;

  return (
    <div className="pub">
      <div className="pub-glow" />

      <header className="pub-header">
        <Link to="/" className="pub-brand" id="nav-brand">
          <img src="/gwg-logo.jpg" alt="GWG Laboratories" />
          <span>NEFERTITI</span>
        </Link>
        <button className="pub-burger" id="nav-burger" aria-label="Toggle menu" onClick={() => setOpen(o => !o)}>
          {open ? <X size={26} /> : <Menu size={26} />}
        </button>
        <nav className={`pub-nav${open ? ' open' : ''}`}>
          <NavLink to="/" end className={linkCls} id="nav-home">Home</NavLink>
          <NavLink to="/contact-us" className={linkCls} id="nav-contact">Contact Us</NavLink>
          <NavLink to="/our-mission" className={linkCls} id="nav-mission">Our Mission</NavLink>
          {FEATURES.auth && <NavLink to="/login" className={linkCls} id="nav-login">Sign in</NavLink>}
          {FEATURES.auth && FEATURES.registration && <NavLink to="/register" className={linkCls} id="nav-register">Register</NavLink>}
          <Link to="/chat-with-nefertiti" className="pub-btn pub-btn-primary pub-btn-sm" id="nav-chat">
            Chat with Nefertiti
          </Link>
        </nav>
      </header>

      <main id="main-content">{children}</main>

      <footer className="pub-footer">
        <div className="pub-footer-grid">
          <div>
            <h4>GWG Laboratories</h4>
            <p>
              GWG Laboratories is committed to respecting your right to privacy, regardless of where you live.
              To deliver privacy, security, and safety to as many people as possible we rely on fine-tuned neural
              networks — and that needs data. Please consider using the advanced dashboard to volunteer feedback.
              If you have any notes, concerns, or recommendations, please reach out. We want and need your input.
            </p>
          </div>
          <div>
            <h4>Site Map</h4>
            <Link to="/">Home</Link>
            <Link to="/contact-us">Contact Us</Link>
            <Link to="/our-mission">Our Mission</Link>
            <Link to="/chat-with-nefertiti">Chat with Nefertiti</Link>
            {FEATURES.auth && <Link to="/login">Sign in</Link>}
            {FEATURES.auth && FEATURES.registration && <Link to="/register">Register</Link>}
          </div>
          <div>
            <h4>Get Involved</h4>
            <Link to="/open-beta-waitlist-signup">Open beta waitlist</Link>
            <Link to="/closed-beta-waitlist-signup">Closed beta testing</Link>
            <a href={GITHUB_URL} target="_blank" rel="noopener noreferrer">GitHub</a>
            <Link to="/privacy-policy">Privacy Policy</Link>
            <Link to="/terms-of-service">Terms of Service</Link>
          </div>
        </div>
        <div className="pub-footer-bottom">Copyright © {new Date().getFullYear()} GWG Laboratories LLC — All Rights Reserved</div>
      </footer>
    </div>
  );
};
