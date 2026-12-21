import React from 'react';
import { Link } from 'react-router-dom';
import { Mail, MapPin, Building2, Rocket } from 'lucide-react';
import { PublicLayout, CONTACT_EMAIL } from './PublicLayout';

export const ContactUs: React.FC = () => (
  <PublicLayout title="Contact Us" description="Contact GWG Laboratories LLC, the team behind Nefertiti AI.">
    <section className="pub-page-hero">
      <div className="pub-narrow">
        <span className="pub-eyebrow">We want to hear from you</span>
        <h1 className="pub-h1">Contact <span className="pub-gradient-text">Us</span></h1>
        <p className="pub-lead">
          NefertitiAI.com is owned and operated by GWG Laboratories LLC. We are a community project that needs input from you.
        </p>
      </div>
    </section>

    <section className="pub-section" style={{ paddingTop: 0 }}>
      <div className="pub-container pub-grid-3">
        <div className="pub-card pub-card-hover">
          <div className="pub-icon"><Mail size={24} /></div>
          <h2 className="pub-h3">Email</h2>
          <p className="pub-text">Email is the best way to reach us.</p>
          <a href={`mailto:${CONTACT_EMAIL}`} className="pub-btn pub-btn-primary pub-btn-sm" id="contact-email">Send an email</a>
        </div>

        <div className="pub-card pub-card-hover">
          <div className="pub-icon"><MapPin size={24} /></div>
          <h2 className="pub-h3">Mailing address</h2>
          <address className="pub-address">
            GWG Laboratories LLC<br />
            500 Westover Dr #37995<br />
            Sanford, NC 27330
          </address>
          <p className="pub-text" style={{ fontSize: '.85rem', marginTop: '1rem', marginBottom: 0 }}>
            Please note this is our mailing address, not our physical address.
          </p>
        </div>

        <div className="pub-card pub-card-hover">
          <div className="pub-icon"><Building2 size={24} /></div>
          <h2 className="pub-h3">GWG Laboratories LLC</h2>
          <p className="pub-text">Learn more about the team, the mission, and why we're building Nefertiti.</p>
          <Link to="/our-mission" className="pub-btn pub-btn-ghost pub-btn-sm" id="contact-mission">Our mission</Link>
        </div>
      </div>
    </section>

    <section className="pub-section" style={{ paddingTop: 0 }}>
      <div className="pub-container">
        <div className="pub-cta">
          <div className="pub-icon" style={{ margin: '0 auto 1.25rem' }}><Rocket size={24} /></div>
          <h2 className="pub-h2">Ready to try Nefertiti AI?</h2>
          <p className="pub-lead" style={{ marginBottom: '2rem' }}>Download the free desktop app for Windows, macOS, or Linux — no invitation code required.</p>
          <Link to="/download" className="pub-btn pub-btn-primary" id="contact-download">Download Nefertiti</Link>
        </div>
      </div>
    </section>
  </PublicLayout>
);
