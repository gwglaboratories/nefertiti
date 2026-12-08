import React from 'react';
import { Link } from 'react-router-dom';
import { motion } from 'framer-motion';
import { MessageSquare, Megaphone, Cpu, ShieldCheck, Lock, HardDrive, Users, ArrowRight } from 'lucide-react';
import { PublicLayout } from './public/PublicLayout';

const pillars = [
  { icon: HardDrive, title: 'AI Ownership', body: 'Anything your AI finds stays yours. Run industry-standard tools on your own machine.' },
  { icon: Users, title: 'Non-technical Interface', body: 'Dozens of open-source projects united in one friendly environment anyone can use.' },
  { icon: Lock, title: 'Private, Local & Secure', body: 'AI network monitoring protects you from AI-enabled viruses and surveillance.' },
];

export const LandingPage: React.FC = () => (
  <PublicLayout title="Home" description="Nefertiti AI gives regular people access to cutting-edge AI tools without giving up ownership. Private, local, and secure.">
    {/* Hero */}
    <section className="pub-section" style={{ paddingTop: '5rem' }}>
      <div className="pub-container pub-grid-2" style={{ gridTemplateColumns: 'minmax(0,1.2fr) minmax(0,0.8fr)', alignItems: 'center' }}>
        <motion.div initial={{ opacity: 0, y: 20 }} animate={{ opacity: 1, y: 0 }} transition={{ duration: 0.6 }}>
          <span className="pub-eyebrow">Nefertiti AI</span>
          <h1 className="pub-h1">
            AI <span className="pub-gradient-text">Ownership</span><br />
            Non-technical Interface<br />
            Private, Local, and Secure
          </h1>
          <p className="pub-lead" style={{ margin: '0 0 2.5rem', maxWidth: '38rem' }}>
            Nefertiti AI gives regular people access to cutting-edge AI tools without giving up ownership. Use industry-standard tools on your own machine through our user-friendly interface, or join our hosted community cloud for faster speeds without compromising your privacy or security.
          </p>
          <div style={{ display: 'flex', gap: '1rem', flexWrap: 'wrap' }}>
            <Link to="/chat-with-nefertiti" className="pub-btn pub-btn-primary" id="hero-chat"><MessageSquare size={18} /> Chat</Link>
            <Link to="/contact-us" className="pub-btn pub-btn-ghost" id="hero-contact">Contact us <Megaphone size={18} style={{ color: 'var(--pub-accent)' }} /></Link>
          </div>
        </motion.div>

        <motion.div initial={{ opacity: 0, scale: 0.9 }} animate={{ opacity: 1, scale: 1 }} transition={{ duration: 0.8 }} style={{ display: 'flex', justifyContent: 'center' }}>
          <div className="pub-card" style={{
            width: '100%', maxWidth: 420, aspectRatio: '1', display: 'flex', flexDirection: 'column', alignItems: 'center', justifyContent: 'center', textAlign: 'center',
            background: 'radial-gradient(circle, rgba(192,253,18,0.15) 0%, rgba(18,20,29,0.8) 70%)', boxShadow: '0 20px 60px rgba(0,0,0,0.5)',
          }}>
            <motion.div className="pub-icon" style={{ width: '5rem', height: '5rem', borderRadius: '1.5rem' }}
              animate={{ boxShadow: ['0 0 20px rgba(192,253,18,0.2)', '0 0 45px rgba(192,253,18,0.5)', '0 0 20px rgba(192,253,18,0.2)'] }}
              transition={{ duration: 3, repeat: Infinity }}>
              <Cpu size={42} />
            </motion.div>
            <h2 className="pub-h3">Sovereign AI Node Active</h2>
            <p style={{ color: 'var(--pub-dim)', fontSize: '.9rem', margin: 0, lineHeight: 1.5 }}>
              Zero data leakage. Post-quantum encrypted vault and multi-agent coordination layer.
            </p>
          </div>
        </motion.div>
      </div>
    </section>

    {/* Pillars */}
    <section className="pub-section" style={{ paddingTop: 0 }}>
      <div className="pub-container pub-grid-3">
        {pillars.map((p, i) => (
          <motion.div key={p.title} className="pub-card pub-card-hover"
            initial={{ opacity: 0, y: 24 }} whileInView={{ opacity: 1, y: 0 }} viewport={{ once: true }} transition={{ delay: i * 0.08 }}>
            <div className="pub-icon"><p.icon size={24} /></div>
            <h3 className="pub-h3">{p.title}</h3>
            <p className="pub-text" style={{ margin: 0, fontSize: '.97rem' }}>{p.body}</p>
          </motion.div>
        ))}
      </div>
    </section>

    {/* Who, what and why */}
    <section className="pub-section pub-section-alt">
      <div className="pub-narrow" style={{ textAlign: 'center' }}>
        <h2 className="pub-h2">Who, what and why</h2>
        <p className="pub-text" style={{ fontSize: '1.12rem', margin: 0 }}>
          We are a small team of regular people who see a problem: regular people can only get access to top-quality AI by utilizing corporate-owned systems. On top of that, regular people have no defense against AI-enabled viruses and surveillance. With Nefertiti AI installed on your system, you not only get access to AI network monitoring to protect you from modern threats, but you also maintain ownership of any information your AI finds. On top of that, you get access to the same top-of-the-line tools that corporations are utilizing without giving up control of your own data and privacy. Nefertiti AI gives you the tools to navigate the modern world while maintaining ownership, privacy, and security.
        </p>
      </div>
    </section>

    {/* Letter from the founder */}
    <section className="pub-section">
      <div className="pub-narrow">
        <motion.div className="pub-letter" initial={{ opacity: 0, y: 24 }} whileInView={{ opacity: 1, y: 0 }} viewport={{ once: true }}>
          <h2 className="pub-h2">A letter from the founder</h2>
          <p className="pub-text" style={{ fontSize: '1.12rem' }}>
            Watching the way AI has developed has alarmed me. With the focus on military applications, mass surveillance, and wealth consolidation, it looks like, despite all AI can do for humanity, it is being focused on destructive ends. Nefertiti AI plans to change that.
          </p>
          <p className="pub-text" style={{ fontSize: '1.12rem', marginBottom: 0 }}>
            Our goal is simple: give regular people access to the same tools the elite use. If only a fraction of a percent of users decide to work towards automating the needs of people as a whole, we will watch our society bloom into a beautiful new age of prosperity.
          </p>
          <div className="pub-signature">— Founder, GWG Laboratories</div>
        </motion.div>
      </div>
    </section>

    {/* CTA */}
    <section className="pub-section" style={{ paddingTop: 0 }}>
      <div className="pub-container">
        <div className="pub-cta">
          <div className="pub-icon" style={{ margin: '0 auto 1.25rem' }}><ShieldCheck size={24} /></div>
          <h2 className="pub-h2">Be among the first to try Nefertiti</h2>
          <p className="pub-lead" style={{ marginBottom: '2rem' }}>Join the open beta waitlist, apply for closed beta testing, or enter your early access code.</p>
          <div style={{ display: 'flex', gap: '1rem', justifyContent: 'center', flexWrap: 'wrap' }}>
            <Link to="/chat-with-nefertiti" className="pub-btn pub-btn-primary" id="cta-access">Get access <ArrowRight size={18} /></Link>
            <Link to="/our-mission" className="pub-btn pub-btn-ghost" id="cta-mission">Read our mission</Link>
          </div>
        </div>
      </div>
    </section>
  </PublicLayout>
);
