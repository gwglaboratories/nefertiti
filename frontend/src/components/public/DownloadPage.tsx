import React, { useMemo } from 'react';
import { Link } from 'react-router-dom';
import {
  ArrowRight,
  CheckCircle2,
  Cloud,
  Download,
  ExternalLink,
  GitBranch,
  HardDrive,
  Laptop,
  Monitor,
  ShieldCheck,
  Terminal,
} from 'lucide-react';
import { PublicLayout, GITHUB_URL } from './PublicLayout';
import { AuthService } from '../../services/auth.service';

const RELEASE_TAG_URL = `${GITHUB_URL}/releases/tag/hive-gui-latest`;

const DOWNLOADS = [
  {
    id: 'windows',
    name: 'Windows',
    arch: '64-bit Installer (.msi)',
    icon: Monitor,
    filename: 'Nefertiti.Hive.GUI_0.1.0_x64_en-US.msi',
    url: 'https://github.com/gwglaboratories/nefertiti/releases/download/hive-gui-latest/Nefertiti.Hive.GUI_0.1.0_x64_en-US.msi',
    buttonLabel: 'Download for Windows',
    steps: [
      'Download and double-click the .msi installer to launch the setup wizard.',
      'If Windows SmartScreen prompts you, click "More info" and then "Run anyway".',
      'Open Nefertiti Hive GUI from your Start Menu — everything runs privately and offline by default.',
      'For free local AI chat on your PC, install Ollama (ollama.com/download) and run: ollama run llama3.2',
    ],
  },
  {
    id: 'macos',
    name: 'macOS',
    arch: 'macOS Disk Image (.dmg)',
    icon: Laptop,
    filename: 'Nefertiti.Hive.GUI_0.1.0_x64.dmg',
    url: 'https://github.com/gwglaboratories/nefertiti/releases/download/hive-gui-latest/Nefertiti.Hive.GUI_0.1.0_x64.dmg',
    buttonLabel: 'Download for macOS',
    steps: [
      'Open the downloaded .dmg file and drag Nefertiti Hive GUI into your Applications folder.',
      'Works on Intel Macs and Apple Silicon (M1–M4) via Rosetta 2.',
      'On first launch, if macOS asks for confirmation, right-click the app in Applications and select Open (or approve it in System Settings → Privacy & Security).',
      'For free local AI chat on your Mac, install Ollama (ollama.com/download) and run: ollama run llama3.2',
    ],
  },
  {
    id: 'linux',
    name: 'Linux',
    arch: 'Ubuntu / Debian 64-bit (.deb)',
    icon: Terminal,
    filename: 'Nefertiti.Hive.GUI_0.1.0_amd64.deb',
    url: 'https://github.com/gwglaboratories/nefertiti/releases/download/hive-gui-latest/Nefertiti.Hive.GUI_0.1.0_amd64.deb',
    buttonLabel: 'Download for Linux (.deb)',
    command: 'sudo apt install "./Nefertiti.Hive.GUI_0.1.0_amd64.deb"',
    steps: [
      'Download the .deb package and install it via terminal using the command below (automatically configures non-root network monitor permissions).',
      'Launch Nefertiti Hive GUI from your desktop application menu or run nefertiti-hive-manager.',
      'For free local AI chat on your PC, install Ollama (ollama.com/download) and run: ollama run llama3.2',
    ],
  },
] as const;

type PlatformId = (typeof DOWNLOADS)[number]['id'];

function detectPlatform(): PlatformId | null {
  if (typeof navigator === 'undefined') return null;
  const ua = `${navigator.userAgent} ${navigator.platform}`.toLowerCase();
  if (ua.includes('win')) return 'windows';
  if (ua.includes('mac')) return 'macos';
  if (ua.includes('linux') || ua.includes('x11')) return 'linux';
  return null;
}

export const DownloadPage: React.FC = () => {
  const user = AuthService.getUser();
  const detectedOs = useMemo(() => detectPlatform(), []);

  return (
    <PublicLayout
      title="Download Nefertiti AI"
      description="Download Nefertiti AI for Windows, macOS, and Linux. Free, private, offline-first desktop AI with optional Cloud Plan processing offloading."
    >
      {/* Hero */}
      <section className="pub-page-hero" style={{ paddingBottom: '2.75rem' }}>
        <div className="pub-narrow">
          <span className="pub-eyebrow">Public Access · Free Desktop App</span>
          <h1 className="pub-h1">
            Download <span className="pub-gradient-text">Nefertiti AI</span>
          </h1>
          <p className="pub-lead">
            Private, local, and secure AI right on your own computer — no invitation code required.
            Choose your operating system below to install Nefertiti Hive GUI.
          </p>
        </div>
      </section>

      {/* Platform Download Cards + Side-by-Side Instructions */}
      <section className="pub-section" style={{ paddingTop: 0, paddingBottom: '3.5rem' }}>
        <div className="pub-container" style={{ display: 'flex', flexDirection: 'column', gap: '1.5rem' }}>
          {DOWNLOADS.map((item) => {
            const Icon = item.icon;
            const isDetected = detectedOs === item.id;
            return (
              <div
                key={item.id}
                className="pub-card pub-card-hover"
                style={{
                  borderColor: isDetected ? 'rgba(192, 253, 18, 0.55)' : undefined,
                  boxShadow: isDetected ? '0 14px 42px rgba(192, 253, 18, 0.08)' : undefined,
                  padding: '2rem',
                }}
              >
                <div
                  style={{
                    display: 'grid',
                    gridTemplateColumns: 'minmax(240px, 0.95fr) minmax(0, 1.45fr)',
                    gap: '2rem',
                    alignItems: 'center',
                  }}
                  className="pub-download-row"
                >
                  {/* Left: Download CTA */}
                  <div style={{ display: 'flex', flexDirection: 'column', alignItems: 'flex-start', gap: '0.85rem' }}>
                    <div style={{ display: 'flex', alignItems: 'center', gap: '0.9rem' }}>
                      <div className="pub-icon" style={{ marginBottom: 0 }}>
                        <Icon size={24} />
                      </div>
                      <div>
                        <div style={{ display: 'flex', alignItems: 'center', gap: '0.55rem', flexWrap: 'wrap' }}>
                          <h2 className="pub-h3" style={{ margin: 0, fontSize: '1.35rem' }}>
                            {item.name}
                          </h2>
                          {isDetected && (
                            <span
                              style={{
                                fontSize: '0.7rem',
                                fontWeight: 700,
                                textTransform: 'uppercase',
                                letterSpacing: '0.08em',
                                padding: '0.2rem 0.55rem',
                                borderRadius: '999px',
                                background: 'rgba(192, 253, 18, 0.16)',
                                border: '1px solid rgba(192, 253, 18, 0.45)',
                                color: 'var(--pub-accent)',
                              }}
                            >
                              Your OS
                            </span>
                          )}
                        </div>
                        <div style={{ fontSize: '0.86rem', color: 'var(--pub-dim)', marginTop: '0.15rem' }}>
                          {item.arch}
                        </div>
                      </div>
                    </div>

                    <a
                      href={item.url}
                      className="pub-btn pub-btn-primary"
                      id={`download-${item.id}`}
                      style={{ width: '100%', maxWidth: '280px' }}
                    >
                      <Download size={18} />
                      <span>{item.buttonLabel}</span>
                    </a>

                    <div
                      style={{
                        fontSize: '0.78rem',
                        color: 'var(--pub-dim)',
                        fontFamily: 'ui-monospace, SFMono-Regular, Menlo, monospace',
                        wordBreak: 'break-all',
                      }}
                    >
                      {item.filename}
                    </div>
                  </div>

                  {/* Right: Installation Instructions */}
                  <div
                    style={{
                      padding: '1.25rem 1.4rem',
                      borderRadius: '1rem',
                      background: 'rgba(8, 9, 13, 0.65)',
                      border: '1px solid rgba(192, 253, 18, 0.14)',
                    }}
                  >
                    <div
                      style={{
                        fontSize: '0.78rem',
                        fontWeight: 700,
                        letterSpacing: '0.1em',
                        textTransform: 'uppercase',
                        color: 'var(--pub-accent)',
                        marginBottom: '0.75rem',
                      }}
                    >
                      Installation Instructions ({item.name})
                    </div>
                    <ol
                      style={{
                        margin: 0,
                        paddingLeft: '1.2rem',
                        display: 'flex',
                        flexDirection: 'column',
                        gap: '0.5rem',
                        color: 'var(--pub-muted)',
                        fontSize: '0.92rem',
                        lineHeight: 1.6,
                      }}
                    >
                      {item.steps.map((step, idx) => (
                        <li key={idx}>{step}</li>
                      ))}
                    </ol>
                    {'command' in item && item.command && (
                      <pre
                        style={{
                          margin: '0.85rem 0 0',
                          padding: '0.7rem 0.9rem',
                          borderRadius: '0.6rem',
                          background: '#05060a',
                          border: '1px solid rgba(192, 253, 18, 0.22)',
                          color: '#e2e8f0',
                          fontSize: '0.82rem',
                          overflowX: 'auto',
                        }}
                      >
                        <code>{item.command}</code>
                      </pre>
                    )}
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      </section>

      {/* Paid Cloud Plan Upgrade Callout */}
      <section className="pub-section" style={{ paddingTop: 0, paddingBottom: '3.5rem' }}>
        <div className="pub-container">
          <div
            className="pub-cta"
            style={{
              textAlign: 'left',
              padding: '2.75rem',
              display: 'grid',
              gridTemplateColumns: 'minmax(0, 1.35fr) minmax(240px, 0.75fr)',
              gap: '2rem',
              alignItems: 'center',
            }}
          >
            <div>
              <span className="pub-eyebrow" style={{ marginBottom: '1rem' }}>
                <Cloud size={14} /> Optional Paid Cloud Plan
              </span>
              <h2 className="pub-h2" style={{ marginBottom: '0.85rem' }}>
                Faster AI without giving up your data
              </h2>
              <p className="pub-text" style={{ marginBottom: '1rem' }}>
                Don&apos;t have a high-end GPU or want faster multi-step tasks? Upgrade to a{' '}
                <strong style={{ color: '#fff' }}>Nefertiti Paid Cloud Plan</strong> to{' '}
                <strong style={{ color: '#fff' }}>
                  offload heavy AI processing to our servers while keeping all of your data stored strictly on the computer where you downloaded Nefertiti.
                </strong>
              </p>
              <ul className="pub-perks" style={{ marginTop: 0 }}>
                <li>
                  <HardDrive size={18} />
                  <span>
                    <strong style={{ color: '#fff' }}>Your data stays on your computer:</strong>{' '}
                    files, passwords, and history remain stored locally on your machine.
                  </span>
                </li>
                <li>
                  <ShieldCheck size={18} />
                  <span>
                    <strong style={{ color: '#fff' }}>RAM-only, zero-log server offloading:</strong>{' '}
                    encrypted in transit with post-quantum cryptography and purged immediately after processing.
                  </span>
                </li>
                <li>
                  <CheckCircle2 size={18} />
                  <span>
                    <strong style={{ color: '#fff' }}>Start with a 7-day free trial:</strong>{' '}
                    connect your personal Product Key inside the desktop app&apos;s Cloud Plan tab.
                  </span>
                </li>
              </ul>
            </div>

            <div
              style={{
                display: 'flex',
                flexDirection: 'column',
                gap: '0.85rem',
                padding: '1.5rem',
                borderRadius: '1.1rem',
                background: 'rgba(8, 9, 13, 0.72)',
                border: '1px solid rgba(192, 253, 18, 0.25)',
                textAlign: 'center',
              }}
            >
              <div style={{ fontWeight: 700, fontSize: '1.05rem', color: '#fff' }}>
                Ready to offload processing?
              </div>
              <p style={{ margin: 0, fontSize: '0.88rem', color: 'var(--pub-dim)', lineHeight: 1.55 }}>
                Upgrade anytime to get your Product Key and plug it straight into your desktop app.
              </p>
              <Link
                to={user ? '/billing' : '/register'}
                className="pub-btn pub-btn-primary"
                id="download-upgrade-plan"
              >
                <span>Upgrade to Paid Plan</span>
                <ArrowRight size={18} />
              </Link>
              {!user && (
                <Link
                  to="/login"
                  style={{ fontSize: '0.86rem', color: 'var(--pub-accent)', textDecoration: 'none', fontWeight: 600 }}
                >
                  Already have an account? Sign in →
                </Link>
              )}
            </div>
          </div>
        </div>
      </section>

      {/* Open Source & Verification */}
      <section className="pub-section" style={{ paddingTop: 0 }}>
        <div className="pub-container pub-grid-2">
          <div className="pub-card">
            <div className="pub-icon">
              <GitBranch size={24} />
            </div>
            <h2 className="pub-h3">Open Source &amp; Verifiable</h2>
            <p className="pub-text" style={{ marginBottom: '1.25rem' }}>
              All of our code and SHA-256 installer checksums are publicly available on GitHub so you can inspect, verify, or build Nefertiti yourself.
            </p>
            <div style={{ display: 'flex', gap: '0.75rem', flexWrap: 'wrap' }}>
              <a
                href={RELEASE_TAG_URL}
                target="_blank"
                rel="noopener noreferrer"
                className="pub-btn pub-btn-ghost pub-btn-sm"
                id="download-checksums"
              >
                <ExternalLink size={15} /> Release Notes &amp; Checksums
              </a>
              <a
                href={GITHUB_URL}
                target="_blank"
                rel="noopener noreferrer"
                className="pub-btn pub-btn-outline pub-btn-sm"
                id="download-github"
              >
                <GitBranch size={15} /> GitHub Repository
              </a>
            </div>
          </div>

          <div className="pub-card">
            <div className="pub-icon">
              <Download size={24} />
            </div>
            <h2 className="pub-h3">Optional Offline AI Engine (Ollama)</h2>
            <p className="pub-text" style={{ marginBottom: '1.25rem' }}>
              To run completely offline local chat without a Cloud Plan, install Ollama on your computer and pull a local model such as{' '}
              <code style={{ color: '#e2e8f0' }}>llama3.2</code>.
            </p>
            <a
              href="https://ollama.com/download"
              target="_blank"
              rel="noopener noreferrer"
              className="pub-btn pub-btn-ghost pub-btn-sm"
              id="download-ollama"
            >
              <ExternalLink size={15} /> Download Ollama
            </a>
          </div>
        </div>
      </section>
    </PublicLayout>
  );
};
