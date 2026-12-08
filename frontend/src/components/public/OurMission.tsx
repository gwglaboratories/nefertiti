import React from 'react';
import { Link } from 'react-router-dom';
import { motion } from 'framer-motion';
import { Code2, Bot, HeartHandshake, GitBranch } from 'lucide-react';
import { PublicLayout, GITHUB_URL } from './PublicLayout';

const goals = [
  {
    icon: Code2,
    title: 'Open and Accessible Development',
    body: [
      "First, we must ensure that the tools used to automate our future are developed in an open, free format, accessible to everyone. There are many individuals and teams that have already recognized this necessity and are doing amazing work. We don't have any intention of replacing them. Instead, we will pull disparate parts of the necessary product together into one tool.",
      'Our flagship product, Nefertiti AI, is designed as an all-in-one platform that bridges the gap between advanced technology and everyday users. Nefertiti AI unites dozens of open-source projects together in one non-technical, user-friendly environment. By its very nature, this is a community-driven project from the beginning. Going forward, we need to expand that community significantly. Building this future requires a collaborative effort, and anyone can help by downloading, testing, and providing feedback. Because this system must be universally usable, non-technical feedback is just as vital as technical expertise.',
    ],
  },
  {
    icon: Bot,
    title: 'Automating Quality of Life',
    body: [
      'The second step is to automate the drivers of our quality of life so that every individual can live well, especially as the global workforce evolves. As robotic systems and AI begin to perform traditional jobs, it is essential that individuals gain personal access to these same technologies to automate the tasks and services they previously paid for with their income.',
      'Importantly, this access can not be in competition with the industrial sector, where these robots will be far outside of the price range of regular people, especially as household incomes drop off. Instead, establishing a parallel pipeline for open-source peer-to-peer development and construction of light-duty robotics able to facilitate everything from gardening to household chores is a necessity. Critically, this pipeline must reduce the cost of these machines faster than household incomes drop off to ensure effective distribution.',
    ],
  },
  {
    icon: HeartHandshake,
    title: 'Centering Human Value in the New Economy',
    body: [
      'Finally, we must direct societal and technological advancement in a way that elevates innately human traits. In this new paradigm, human ingenuity, interpersonal connection, and organically generated training data—strictly controlled by the individuals who generate it—must become the primary economic drivers of value. While these elements could theoretically be automated, doing so would result in a fundamentally inferior and disconnected world.',
      'This is the primary reason why the fight for privacy is so important. In the coming economy, your data is far more valuable than your labor. If individuals do not have privacy, then individuals do not have their primary economic value-add. By protecting and prioritizing these human elements, we ensure that technological advancement serves to enhance, rather than replace, the human experience. This is the final step and is, as of yet, ephemeral. Community input on how to do this is needed and greatly appreciated.',
    ],
  },
];

export const OurMission: React.FC = () => (
  <PublicLayout title="Our Mission" description="GWG Laboratories' mission: open, accessible AI that automates quality of life and centers human value.">
    <section className="pub-page-hero">
      <div className="pub-narrow">
        <span className="pub-eyebrow">GWG Laboratories</span>
        <h1 className="pub-h1">Our <span className="pub-gradient-text">Mission</span></h1>
        <p className="pub-lead">Building a future we are proud to pass down to our children.</p>
      </div>
    </section>

    <section className="pub-section pub-section-alt">
      <div className="pub-narrow">
        <p className="pub-text">
          At GWG Laboratories, we built our foundation on recognizing a recurring historical pattern. When genetically modified foods were first introduced, they brought the promise of ending world hunger and transforming barren landscapes into thriving ecosystems. Instead, driven by corporate profit, the technology was largely redirected toward resisting toxins for mass crop dusting.
        </p>
        <p className="pub-text">
          Today, artificial intelligence stands at a similar crossroads. While the potential to elevate humanity is unprecedented, much of the current development is focused solely on concentrating wealth for a select few. However, there is a massive difference this time: <strong style={{ color: '#fff' }}>regular people have power.</strong>
        </p>
        <p className="pub-text" style={{ marginBottom: 0 }}>
          Our primary mission is to ensure we build a future we are proud to pass down to our children. By automating the critical building blocks of society, we can eliminate unnecessary toil and guarantee that everyone, globally, has access to the comfort, safety, and security currently enjoyed by only a minority. To achieve this objective, we are focused on three core goals.
        </p>
      </div>
    </section>

    <section className="pub-section">
      <div className="pub-container" style={{ display: 'grid', gap: '2rem' }}>
        {goals.map((g, i) => (
          <motion.article
            key={g.title}
            className="pub-card pub-card-hover"
            initial={{ opacity: 0, y: 30 }}
            whileInView={{ opacity: 1, y: 0 }}
            viewport={{ once: true, margin: '-80px' }}
            transition={{ duration: 0.5, delay: i * 0.05 }}
          >
            <div style={{ display: 'flex', gap: '1.5rem', alignItems: 'flex-start', flexWrap: 'wrap' }}>
              <div className="pub-icon"><g.icon size={26} /></div>
              <div style={{ flex: 1, minWidth: 'min(16rem, 100%)' }}>
                <div className="pub-goal-num">Goal {i + 1}</div>
                <h2 className="pub-h3" style={{ fontSize: '1.5rem' }}>{g.title}</h2>
                {g.body.map((p, j) => (
                  <p key={j} className="pub-text" style={j === g.body.length - 1 ? { marginBottom: 0 } : undefined}>{p}</p>
                ))}
              </div>
            </div>
          </motion.article>
        ))}
      </div>
    </section>

    <section className="pub-section" style={{ paddingTop: 0 }}>
      <div className="pub-container">
        <div className="pub-cta">
          <h2 className="pub-h2">Help shape a better tomorrow</h2>
          <p className="pub-lead" style={{ marginBottom: '2rem' }}>
            These short- and long-term goals represent the core purpose for which GWG Laboratories was founded. While our vision is global, the work begins at the grassroots level, relying on a community that shares our commitment to an equitable, automated future. There is no reason for future generations to struggle when the tools for universal prosperity are within our grasp. We are starting small to build something necessary. If this mission speaks to you and you want to help shape a better tomorrow, check out our GitHub and get involved!
          </p>
          <div style={{ display: 'flex', gap: '1rem', justifyContent: 'center', flexWrap: 'wrap' }}>
            <a href={GITHUB_URL} target="_blank" rel="noopener noreferrer" className="pub-btn pub-btn-primary" id="mission-github"><GitBranch size={18} /> Get involved on GitHub</a>
            <Link to="/chat-with-nefertiti" className="pub-btn pub-btn-ghost" id="mission-join">Join the beta</Link>
          </div>
        </div>
      </div>
    </section>
  </PublicLayout>
);