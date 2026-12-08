import React from 'react';
import { motion } from 'framer-motion';
import { PublicLayout } from './PublicLayout';

interface Props {
  title: string;
  description: string;
  icon: React.ReactNode;
  effective: string;
  children: React.ReactNode;
}

/** Shared shell for legal documents (Privacy Policy, Terms of Service). */
export const LegalPage: React.FC<Props> = ({ title, description, icon, effective, children }) => (
  <PublicLayout title={title} description={description}>
    <section className="pub-page-hero" style={{ paddingBottom: '2.5rem' }}>
      <div className="pub-narrow">
        <div className="pub-icon" style={{ margin: '0 auto 1.25rem' }}>{icon}</div>
        <h1 className="pub-h1">{title}</h1>
        <p className="pub-lead" style={{ fontSize: '.95rem' }}>
          Effective Date: {effective} • Published by <strong style={{ color: '#fff' }}>GWG Laboratories LLC</strong>
        </p>
      </div>
    </section>
    <section className="pub-section" style={{ paddingTop: 0 }}>
      <div className="pub-narrow">
        <motion.div className="pub-card pub-legal" initial={{ opacity: 0, y: 20 }} animate={{ opacity: 1, y: 0 }} transition={{ duration: 0.4 }}>
          {children}
        </motion.div>
      </div>
    </section>
  </PublicLayout>
);
