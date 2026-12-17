import React from 'react';
import { ShieldCheck } from 'lucide-react';
import { LegalPage } from './public/LegalPage';

const privacyMail = <a href="mailto:privacy@gwglaboratories.com">privacy@gwglaboratories.com</a>;

export const PrivacyPolicy: React.FC = () => (
  <LegalPage
    title="Privacy Policy"
    description="How GWG Laboratories LLC collects, uses, and safeguards your personal data when you use our Services."
    icon={<ShieldCheck size={26} />}
    effective="October 8, 2026"
  >
    <section>
      <p>
        This Privacy Policy explains how <strong>GWG Laboratories LLC</strong>, an independent entity owned and operated by <strong>H&amp;H Family Holdings LLC</strong> ("we," "us," or "our"), collects, uses, discloses, and safeguards your personal data when you use our website, AI software-as-a-service (SaaS) platform, desktop and web client applications, and related services (collectively, the "Services").
      </p>
      <p>
        This Privacy Policy is incorporated by reference into our Terms of Service.
      </p>
    </section>

    <section>
      <h2>1. Architectural Commitment: Local-First Privacy</h2>
      <p>
        Our Services are engineered around a local-first, zero-retention paradigm. We believe that your thoughts, prompts, workflows, and autonomous agent memories belong entirely to you. By decoupling persistent user state from computational execution, we ensure that:
      </p>
      <ul>
        <li>Your conversation history, embeddings, and episodic memories remain exclusively on your device.</li>
        <li>Our computational servers operate strictly as stateless, ephemeral execution environments.</li>
        <li>You maintain independent auditability over any outbound network traffic initiated by the client software.</li>
      </ul>
    </section>

    <section>
      <h2>2. Information We Collect</h2>
      <p>We collect personal data only to the minimum extent necessary to operate, license, and maintain the Services.</p>
      <ul>
        <li><strong>Identifiers and Account Credentials:</strong> Name, email address, password hashes, and authentication tokens provided during registration.</li>
        <li><strong>Commercial and Billing Data:</strong> Payment details, subscription status (e.g., Free/Base Tier vs. Paid Tier), and transaction records. (Payment card details are collected and processed directly by our third-party payment processors; we do not store raw credit card numbers).</li>
        <li><strong>Network, System, and Connection Metadata:</strong> IP addresses and essential connection metadata strictly required to route requests, enforce rate limits, and maintain security. We do not collect non-essential diagnostic telemetry or automated crash reports.</li>
        <li><strong>User-Generated Content and AI Inputs:</strong> Text prompts, code snippets, attached files, system instructions, and agent reasoning scratchpads. As detailed in Section 3, all user-generated content and AI memory stores remain on your local device by default and are never stored persistently on our servers.</li>
      </ul>
    </section>

    <section>
      <h2>3. How We Process AI Data: Local Execution vs. Ephemeral Cloud Compute</h2>
      <p>We divide our compute and data infrastructure into distinct operational tiers based on your account settings and subscription level:</p>

      <h3>A. Base Tier: 100% Client-Side Operation (The Default)</h3>
      <p>Unless you explicitly opt into a paid compute plan, our Services function entirely on your local hardware:</p>
      <ul>
        <li><strong>Local Storage &amp; Vault:</strong> Your local application state, custom settings, and encrypted credential vault (<code>vault.enc</code>) are stored strictly on your local device. Dedicated local vector/embedding memory stores are planned for upcoming releases and will remain strictly local.</li>
        <li><strong>Local Inference:</strong> AI inferences run directly on your device utilizing local models. Zero prompt text, vector embeddings, contextual memory chunks, or generated outputs are transmitted to GWG Laboratories LLC servers.</li>
        <li><strong>Network Transparency Monitor:</strong> The client application provides an embedded traffic monitor allowing you to audit outbound connections and verify that your prompts and memories do not leave your local machine.</li>
      </ul>

      <h3>B. Paid Tier: Ephemeral Company Processing</h3>
      <p>If you subscribe to a paid tier to access enhanced performance, larger models, or high-throughput agent execution, inference is offloaded to our private server infrastructure under strict zero-logging controls:</p>
      <ul>
        <li><strong>Stateless Payload Transmission:</strong> When an agent task executes, the client application compiles a stateless request payload and transmits it securely to our company servers utilizing post-quantum encryption (ML-KEM-768 + AES-256-GCM).</li>
        <li><strong>Volatile In-Memory Processing (No Logs):</strong> Inferences run on our company infrastructure. Our server environments are hardened with logging pipelines disabled for user prompt histories, embeddings, or AI outputs. Incoming prompt payloads, intermediate agent scratchpads, and generated completions are held only in RAM for the milliseconds required to compute the response, streamed back to your device, and immediately flushed.</li>
        <li><strong>Zero Server-Side Persistent Storage:</strong> Our compute servers maintain no persistent relational databases, vector databases, or disk-backed queues for user prompt histories, embeddings, or AI outputs.</li>
        <li><strong>Automated In-Memory Guardrails:</strong> To prevent the utilization of our Paid Tier infrastructure for explicitly illegal activities, our ephemeral compute pipeline utilizes automated in-memory safety guardrails. These guardrails operate entirely within volatile memory (RAM) and evaluate payloads in real-time. If a prompt or generated output triggers a safety violation, the system will automatically block the request and return a standard refusal message. Crucially, this process is completely stateless. Triggering a guardrail refusal does not cause your prompt, identity, or generated text to be logged, saved, or queued for human review. The blocked interaction is instantly flushed from RAM just like a successful generation. While we cannot and do not read your prompts, we maintain a volatile, in-memory counter keyed by a hashed account identifier to temporarily suspend accounts exhibiting rapid, repeated guardrail violations.</li>
      </ul>

      <h3>C. Upstream AI Routing (Ollama Cloud &amp; OpenRouter with Enforced Zero Data Retention)</h3>
      <p>When a Paid Tier request requires specialized foundation models routed outside our internal server, our servers dispatch the payload via API integrations:</p>
      <ul>
        <li><strong>Ollama Cloud:</strong> Operations routed to Ollama Cloud infrastructure are executed under Ollama’s Zero Data Retention (ZDR) policy, prohibiting data persistence or use for model training.</li>
        <li><strong>OpenRouter API (Strict ZDR Enforced):</strong> External foundation model calls through OpenRouter are submitted with enforced Zero Data Retention flags (<code>provider.zdr = true</code>) and account-level no-logging policies. Upstream model providers are contractually and technically prohibited from retaining your prompts or outputs, or utilizing your inputs to train or fine-tune public or proprietary AI models.</li>
      </ul>

      <h3>D. Proprietary Model Training Disclosure</h3>
      <p>
        GWG Laboratories LLC does not use your Personal Data, prompts, local vector memories, codebase contexts, or ephemeral cloud payloads to train, fine-tune, or evaluate our internal foundation models. If you voluntarily submit input via an explicit dashboard feedback button (e.g., reporting a bug or submitting a rating), only that specific user-submitted snippet is collected and used to improve system reliability.
      </p>
    </section>

    <section>
      <h2>4. How We Use Your Information</h2>
      <p>We use your information strictly for the following operational and commercial purposes:</p>
      <ul>
        <li>To authenticate user accounts, enforce licensing tiers, and manage subscription billing.</li>
        <li>To execute requested ephemeral inference jobs across our server for active Paid Tier sessions.</li>
        <li>To communicate essential security notices, software updates, and billing confirmations.</li>
        <li>To detect and prevent abusive network attacks, security breaches, or fraud against our infrastructure.</li>
        <li>To comply with statutory tax, accounting, and legal requirements.</li>
      </ul>
    </section>

    <section>
      <h2>5. How We Share Your Information</h2>
      <p>We do not sell, rent, or trade your Personal Data. We share data only under the following limited conditions:</p>
      <ul>
        <li><strong>Infrastructure Service Providers:</strong> Trusted vendors providing essential underlying operations—including our Merchant of Record payment processor (Polar.sh), cloud hosting infrastructure, and TLS-encrypted transactional email delivery (AWS SES, not end-to-end encrypted email)—plus strictly optional web/account integrations where explicitly enabled (such as waitlist onboarding communications, optional Google Sign-In, or opt-in public web research queries via Wikipedia/arXiv/Firecrawl). We prioritize self-hosted and locally bundled components so that no external third-party integration collecting user data is critical to core desktop functionality. All providers are vetted for strict confidentiality and data-protection compliance.</li>
        <li><strong>Statutory and Legal Compliance:</strong> If compelled by a lawful subpoena, court order, or valid government request, we will disclose only the specific data physically present on our systems. Because we do not store chat histories, vector embeddings, or ephemeral prompt payloads, we cannot provide records of your AI sessions. The only data we can produce in response to a valid legal request is basic account metadata (e.g., registered email address, subscription tier, and payment processor references).</li>
        <li><strong>Corporate Transactions:</strong> In the event of a merger, acquisition, reorganization, or sale of company assets, customer account metadata (e.g., account emails and active subscription statuses) may be transferred under standard non-disclosure terms.</li>
      </ul>
    </section>

    <section>
      <h2>6. Data Retention and Deletion</h2>
      <ul>
        <li><strong>Client-Side Data (Under Your Control):</strong> Because your chat transcripts, agent memories, and vector databases reside on your local machine, retention is completely within your control. You may permanently delete your data at any time by clearing your application cache or deleting the local database directory.</li>
        <li><strong>Server-Side Account Records &amp; Inactivity Deletion:</strong> Account profile details and billing/subscription records are retained while your account is active, or as required by applicable tax, commercial, and financial record-keeping laws. Inactive accounts are automatically purged after 180 days of inactivity following progressive reminder emails.</li>
        <li><strong>Immediate Erasure &amp; Backup Timelines:</strong> Upon receiving an account deletion request (or upon automatic 180-day inactivity purge), user account records are immediately purged from active production systems and connected stores. Encrypted fragments residing in immutable, automated system disaster-recovery backups are permanently overwritten and destroyed within thirty (30) days.</li>
      </ul>
    </section>

    <section>
      <h2>7. Universal Privacy Rights (U.S. &amp; International)</h2>
      <p>
        Regardless of your geographic location, GWG Laboratories LLC provides a universal baseline of comprehensive privacy rights to all users globally. These rights align with and frequently exceed the standards set by the California Consumer Privacy Act (CCPA/CPRA), the Virginia Consumer Data Protection Act (VCDPA), the European General Data Protection Regulation (GDPR), and the UK Data Protection Act among others:
      </p>
      <ul>
        <li><strong>Right to Know and Access:</strong> You may request details on the categories of personal information we maintain about your account and obtain a portable copy of those records.</li>
        <li><strong>Right to Rectification:</strong> You may request correction of inaccurate account or profile data.</li>
        <li><strong>Right to Erasure / Deletion:</strong> You may request the permanent deletion of your account and associated server records.</li>
        <li><strong>Right to Restrict or Object to Processing:</strong> You may object to the processing of your personal data under specific statutory circumstances.</li>
        <li><strong>Right to Non-Discrimination:</strong> Exercising your statutory privacy rights will never result in degraded performance, altered pricing, or discriminatory service.</li>
        <li><strong>Absolute Prohibition on Sale and Cross-Context Profiling:</strong> We never sell your personal data or process user data for cross-context behavioral advertising.</li>
      </ul>
      <p>To exercise these rights, email {privacyMail}. We respond to verified requests within 45 days.</p>
    </section>

    <section>
      <h2>8. Cookies and Local Application Storage</h2>
      <p>
        Our web properties utilize strictly necessary cookies and local storage tokens (such as <code>localStorage</code> or session cookies) solely for secure user authentication, active session maintenance, and billing tier verification. We do not deploy third-party advertising cookies, cross-site trackers, or behavioral analytics pixels.
      </p>
    </section>

    <section>
      <h2>9. Security Safeguards</h2>
      <p>We maintain rigorous technical, administrative, and physical safeguards:</p>
      <ul>
        <li>Post quantum encryption for all client-server communications.</li>
        <li>Hardened server instances.</li>
        <li>Volatile memory-only (RAM) execution pipelines for ephemeral Paid Tier workloads, with prompt and AI output logging disabled to avoid writing ephemeral payloads to disk or application logs.</li>
        <li>Client-side architecture that leaves persistent cryptographic keys and private data stores under the user's direct custody.</li>
      </ul>
    </section>

    <section>
      <h2>10. Data Breach Notification</h2>
      <p>
        In the event of a security incident that impacts personal data under our custody (such as account credentials or billing records), we will notify affected individuals and relevant regulatory authorities within statutory timelines, detailing the nature of the event, affected data fields, and remediation measures taken.
      </p>
      <p>
        In the event that company hardware is seized by legal means or we receive a valid legal order, we will notify users if and when legally permitted. Please note that violation of our Terms of Service revokes your license to use the Services. While our architecture prevents us from logging or reviewing your ephemeral AI prompts (as detailed in Section 3), we reserve the right to terminate accounts, log account metadata (such as login IP and billing info), and cooperate with law enforcement if we receive external verification that an account is being used for illegal activities.
      </p>
    </section>

    <section>
      <h2>11. International Data Transfers</h2>
      <p>
        If you access our Services from outside the United States, your account and billing information, along with any ephemeral Paid Tier execution payloads, may be transferred to and processed within the United States or other jurisdictions where our cloud infrastructure operates. We employ standard contractual clauses and established data-protection safeguards to ensure your data remains protected in accordance with this policy.
      </p>
    </section>

    <section>
      <h2>12. Children's Privacy</h2>
      <p>
        Our Services are strictly directed to individuals aged 18 and older. We do not knowingly solicit or collect Personal Data from children. If we discover that an individual under the legal age of majority has provided us with personal data, we will immediately delete the associated account records.
      </p>
    </section>

    <section>
      <h2>13. Governing Law and Jurisdiction</h2>
      <p>
        This Privacy Policy and any related legal disputes shall be governed by and construed in accordance with the laws of the Commonwealth of Virginia, United States, without regard to conflict of law principles. Any legal proceeding arising under or in connection with this Policy shall be brought exclusively in the state or federal courts located in Virginia.
      </p>
    </section>

    <section>
      <h2>14. Changes to This Privacy Policy</h2>
      <p>
        We may revise this Privacy Policy periodically to reflect architectural updates, regulatory developments, or new features. When updates are published, we will revise the "Effective Date" at the top of this document. Material changes impacting data handling will be communicated via in-app notification or direct email.
      </p>
    </section>

    <section>
      <h2>15. Severability</h2>
      <p>
        If any provision of this Agreement is held invalid or unenforceable, that provision will be modified to reflect the parties' original intent as closely as possible. The remaining provisions of this Agreement will remain in full force and effect, unless the severance of the invalid provision fundamentally alters the economic substance or core purpose of this Agreement.
      </p>
    </section>

    <section>
      <h2>16. Contact Information</h2>
      <p>For privacy inquiries, rights requests, or technical questions regarding our zero-retention architecture, contact:</p>
      <div className="pub-legal-callout">
        <strong>Privacy Office:</strong> {privacyMail}<br /><br />
        <strong>Corporate Mailing Address:</strong><br />
        GWG Laboratories LLC<br />
        500 Westover Dr #37995<br />
        Sanford, NC 27330<br />
        United States<br /><br />
        <strong>Registered Agent (Legal Notices Only):</strong><br />
        H&amp;H Family Holdings LLC<br />
        8401 Mayland Dr Ste S<br />
        Richmond, VA 23294<br />
        United States
      </div>
    </section>
  </LegalPage>
);