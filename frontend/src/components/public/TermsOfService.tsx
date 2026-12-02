import React from 'react';
import { FileText } from 'lucide-react';
import { LegalPage } from './LegalPage';
import { Link } from 'react-router-dom';

export const TermsOfService: React.FC = () => (
  <LegalPage
    title="Terms of Service"
    description="Terms of Service governing your access to and use of our commercial AI SaaS platform, managed cloud compute offerings, and related services, operated by GWG Laboratories LLC."
    icon={<FileText size={26} />}
    effective="October 2, 2026"
  >
    <section>
      <p>
        Welcome to GWG Laboratories LLC (&quot;Company,&quot; &quot;we,&quot; &quot;us,&quot; or &quot;our&quot;). GWG Laboratories LLC is an independent entity owned and operated by H&amp;H Family Holdings LLC.
      </p>
      <p>
        These Terms of Service (&quot;Terms&quot;) govern your access to and use of our <strong>commercial</strong> AI software-as-a-service (SaaS) platform, managed cloud compute offerings, and related premium support or API services (collectively, the &quot;Commercial Services&quot;).
      </p>
    </section>

    <section>
      <h2>1. Scope of Terms: Commercial Services vs. Open Source Software</h2>
      <p>
        Our core software is built in the open. It is critical to distinguish between our managed Commercial Services and our free, open-source codebase.
      </p>
      <ul>
        <li>
          <p>
            <strong>Commercial Services:</strong> If you create an account on our platform, utilize our managed cloud infrastructure, pay for subscription tiers, or route data through our paid commercial APIs, you are using our Commercial Services and are fully bound by these Terms.
          </p>
        </li>
        <li>
          <p>
            <strong>Open Source Software:</strong> If you simply download our source code from GitHub or our website to run locally or self-host on your own hardware—without utilizing our Commercial Services—your use is <strong>not</strong> governed by these Terms. Instead, your use of the software is governed strictly by the permissive open-source license (e.g., MIT License or Apache License 2.0) applied to the repository at the time of download.
          </p>
        </li>
      </ul>
    </section>

    <section>
      <h2>2. Open Source Licenses and Third-Party Dependencies</h2>
      <p>
        We believe in open-source transparency. There is no hidden proprietary code in our core architecture. However, you acknowledge the following if you interact with the codebase:
      </p>
      <ul>
        <li>
          <p>
            <strong>Our Code:</strong> The core software we develop is released under permissive open-source licensing (MIT and/or Apache 2.0).
          </p>
        </li>
        <li>
          <p>
            <strong>Third-Party Dependencies:</strong> Our system relies on a large ecosystem of third-party open-source dependencies, libraries, and sub-processors. Each of these dependencies is licensed under its own respective open-source license. By downloading or self-hosting the software, you are responsible for complying with the licenses of all underlying dependencies.
          </p>
        </li>
      </ul>
    </section>

    <section>
      <h2>3. Modification and Complete Transfer of Liability</h2>
      <p>
        Our commercial liability and operational guarantees extend <strong>solely</strong> to the specific, unmodified, managed SaaS environment that we host, maintain, and bill you for.
      </p>
      <p>
        <strong>If you modify the open-source code, alter the deployment architecture, or self-host the application outside of our managed Commercial Services, you assume 100% of the liability for that system.</strong> We explicitly disclaim all liability for any security breaches, data loss, compliance violations, or system failures that occur on modified or self-hosted instances.
      </p>
    </section>

    <section>
      <h2>4. Privacy and Data Processing</h2>
      <p>
        Your use of the Commercial Services is subject to our <Link to="/privacy-policy"><strong>Privacy Policy</strong></Link>, which is incorporated into these Terms by reference. Please review the Privacy Policy to understand how we collect, use, and share your information, and how we handle data routed through third-party AI sub-processors like OpenRouter and Ollama Cloud.
      </p>
    </section>

    <section>
      <h2>5. Eligibility and Account Security</h2>
      <p>
        You must be at least 18 years of age (or the age of majority in your jurisdiction) to use our Commercial Services. You are solely responsible for safeguarding your account credentials and for all activities that occur under your account. You must notify us immediately of any unauthorized use of your account.
      </p>
    </section>

    <section>
      <h2>6. Acceptable Use of Commercial Services</h2>
      <p>You agree not to use the Commercial Services to:</p>
      <ul>
        <li><p>Violate any applicable local, state, national, or international law.</p></li>
        <li><p>Generate, distribute, or promote content that is illegal, defamatory, harassing, or sexually explicit.</p></li>
        <li><p>Interfere with or disrupt the integrity, security, or performance of our cloud infrastructure.</p></li>
        <li><p>Launch automated attacks, illegal scraping routines, or denial-of-service operations against our servers or any others.</p></li>
      </ul>
    </section>

    <section>
      <h2>7. Disclaimer of Warranties</h2>
      <p>
        THE COMMERCIAL SERVICES ARE PROVIDED ON AN &quot;AS-IS&quot; AND &quot;AS-AVAILABLE&quot; BASIS. TO THE MAXIMUM EXTENT PERMITTED BY LAW, GWG LABORATORIES LLC DISCLAIMS ALL WARRANTIES, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO IMPLIED WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE, AND NON-INFRINGEMENT. WE DO NOT WARRANT THAT THE SERVICES WILL BE UNINTERRUPTED, ERROR-FREE, OR COMPLETELY SECURE.
      </p>
    </section>

    <section>
      <h2>8. Limitation of Liability</h2>
      <p>
        TO THE MAXIMUM EXTENT PERMITTED BY LAW, IN NO EVENT SHALL GWG LABORATORIES LLC, H&amp;H FAMILY HOLDINGS LLC, OR THEIR MANAGERS, MEMBERS, OFFICERS, EMPLOYEES, OR AGENTS BE LIABLE FOR ANY INDIRECT, PUNITIVE, INCIDENTAL, SPECIAL, CONSEQUENTIAL, OR EXEMPLARY DAMAGES, INCLUDING WITHOUT LIMITATION DAMAGES FOR LOSS OF PROFITS, GOODWILL, USE, DATA, OR OTHER INTANGIBLE LOSSES, ARISING OUT OF OR RELATING TO THE USE OF, OR INABILITY TO USE, THE COMMERCIAL SERVICES.
      </p>
      <p>
        IN NO EVENT SHALL OUR TOTAL CUMULATIVE LIABILITY TO YOU FOR ANY CLAIM ARISING OUT OF YOUR USE OF THE COMMERCIAL SERVICES EXCEED THE AMOUNT YOU ACTUALLY PAID TO US IN THE TWELVE (12) MONTHS PRECEDING THE CLAIM.
      </p>
    </section>

    <section>
      <h2>9. Intellectual Property Ownership</h2>
      <p>
        Users retain full ownership of all intellectual property they generate, upload, or submit while using our Services. By submitting intellectual property to us, you warrant and represent that you possess all necessary rights, licenses, and permissions to provide such material and that doing so does not infringe upon or violate the rights of any third party.
      </p>
    </section>

    <section>
      <h2>10. Open Source Stance and Infrastructure</h2>
      <p>
        As an open-source company, we do not maintain closed or proprietary software algorithms. We actively strive to keep our underlying infrastructure out of centralized big data centers, prioritizing deployments directly on users&#39; local systems or on independent, decentralized servers. If you have a home server and would like to host a commercial instance of our SaaS offering email us at <a href="mailto:contact@gwglaboratories.com"><u>contact@gwglaboratories.com</u></a> and we will happily discuss the opportunity.
      </p>
    </section>

    <section>
      <h2>11. Service Level Agreements (SLAs) and Uptime</h2>
      <p>
        Due to our reliance on a decentralized, independent server hosting model and local execution options, we cannot offer traditional high-availability Service Level Agreements (SLAs) or guaranteed uptime metrics typical of major centralized data-center SaaS providers. Services are provided on a best-effort basis. In order to be eligible to host our service you must have a battery buffered server and internet that will not go down with a 30 second or less loss in power.
      </p>
    </section>

    <section>
      <h2>12. Billing</h2>
      <p>
        We do not currently offer paid membership tiers or paid subscription features. Comprehensive billing terms, payment processing rules, and pricing terms will be incorporated into these Terms if and when paid features are introduced.
      </p>
    </section>

    <section>
      <h2>13. Account Termination and Suspension</h2>
      <p>
        We reserve the right to suspend or terminate your access to the Commercial Services at our sole discretion, without prior notice, for conduct that we believe violates these Terms, harms other users, or damages our platform operations or reputation.
      </p>
    </section>

    <section>
      <h2>14. Beta and Experimental Services</h2>
      <p>
        From time to time, we may offer access to features, tools, or services designated as beta, experimental, preview, or early access (&quot;Beta Services&quot;). Beta Services are provided strictly &quot;AS-IS&quot; and &quot;AS-AVAILABLE,&quot; may contain bugs or errors, and may be modified, suspended, or discontinued at any time without notice. We make no representations or warranties regarding the reliability, security, or availability of any Beta Services.
      </p>
    </section>

    <section>
      <h2>15. Feedback License</h2>
      <p>
        If you provide us with any feedback, suggestions, ideas, or feature requests regarding the Commercial Services or our open-source software (&quot;Feedback&quot;), you hereby grant GWG Laboratories LLC a non-exclusive, perpetual, irrevocable, royalty-free, worldwide license to use, incorporate, modify, publish, and exploit such Feedback for any purpose, including product enhancement and commercial development, without obligation or compensation to you.
      </p>
    </section>

    <section>
      <h2>16. Export Control and Sanctions Compliance</h2>
      <p>
        You represent and warrant that your access to and use of the Commercial Services, software, and underlying technology complies fully with all applicable export control and economic sanctions laws and regulations, including those of the United States. You agree not to access, export, re-export, or transfer any portion of the Services to embargoed or sanctioned countries, regions, or entities listed on restricted party lists maintained by applicable governmental authorities.
      </p>
    </section>

    <section>
      <h2>17. Content Generation, Guardrails, and Enforcement</h2>
      <p>
        You are solely responsible for all content, prompts, data, and inputs submitted to, and outputs generated by, our Services (&quot;Generated Content&quot;). While we exercise due diligence in implementing technical guardrails and automated safety filters, AI-generated outputs are probabilistic and may occasionally contain unexpected or inaccurate material. You must verify all outputs before acting on generated data.
      </p>
      <p>
        Any intentional bypass, modification, jailbreaking, or circumvention of our automated safety filters or guardrails constitutes a material breach of these Terms. As detailed in our Privacy Policy, our infrastructure relies on stateless, in-memory processing and does not actively log, review, or retain your prompts or generated content. However, we reserve the explicit right to monitor account-level metadata (such as the frequency of guardrail triggers or API failure rates) to detect abusive behavior. We may suspend or terminate your account without notice and report relevant metadata to law enforcement if we detect a pattern of safety violations or receive external verification that your account is being used for illegal activities.
      </p>
    </section>

    <section>
      <h2>18. Licensing Information Location</h2>
      <p>
        Detailed open-source licensing terms, repository source files, component notices, and third-party dependency licenses are publicly available and maintained in our official <a href="https://github.com" target="_blank" rel="noopener noreferrer"><u>GitHub repository</u></a>.
      </p>
    </section>

    <section>
      <h2>19. User Indemnification</h2>
      <p>
        You agree to defend, indemnify, and hold harmless GWG Laboratories LLC, its parent company, affiliates, officers, and employees from and against any claims, liabilities, damages, losses, and expenses (including legal fees) arising out of or in any way connected with your access to or use of the Services, your content, or your breach of these Terms.
      </p>
    </section>

    <section>
      <h2>20. Force Majeure</h2>
      <p>
        Neither party shall be liable for any failure or delay in performance resulting from causes beyond its reasonable control, including but not limited to acts of God, natural disasters, war, terrorism, riots, embargoes, acts of civil or military authorities, fire, floods, accidents, network infrastructure failures, or severe disruptions to independent server networks.
      </p>
    </section>

    <section>
      <h2>21. Mandatory Arbitration and Class Action Waiver</h2>
      <p>
        <strong>PLEASE READ THIS SECTION CAREFULLY. IT AFFECTS YOUR LEGAL RIGHTS.</strong>
      </p>
      <h3>A. Mandatory Arbitration</h3>
      <p>
        Any dispute, claim, or controversy arising out of or relating to these Terms, the Privacy Policy, or the breach, termination, enforcement, interpretation, or validity thereof, shall be determined by binding arbitration in Richmond, Virginia, before one arbitrator. The arbitration shall be administered by the American Arbitration Association (AAA) pursuant to its Commercial Arbitration Rules. Judgment on the Award may be entered in any court having jurisdiction.
      </p>
      <h3>B. Class Action Waiver</h3>
      <p>
        <strong>YOU AND GWG LABORATORIES LLC AGREE THAT EACH MAY BRING CLAIMS AGAINST THE OTHER ONLY IN YOUR OR ITS INDIVIDUAL CAPACITY, AND NOT AS A PLAINTIFF OR CLASS MEMBER IN ANY PURPORTED CLASS OR REPRESENTATIVE PROCEEDING.</strong> The arbitrator may not consolidate more than one person&#39;s claims.
      </p>
    </section>

    <section>
      <h2>22. Governing Law and Venue</h2>
      <p>
        These Terms shall be governed by and construed in accordance with the laws of the Commonwealth of Virginia, without giving effect to any principles of conflicts of law. Subject to the mandatory arbitration provision, any legal action or proceeding arising under these Terms will be brought exclusively in the federal or state courts located in Virginia.
      </p>
    </section>

    <section>
      <h2>23. Modifications to the Terms</h2>
      <p>
        We reserve the right to modify these Terms at any time. If we make material changes, we will notify you by updating the &quot;Effective Date&quot; at the top of these Terms and, where appropriate, through a notification within the Services or via email.
      </p>
    </section>

    <section>
      <h2>24. Assignment</h2>
      <p>
        You may not assign or transfer these Terms, by operation of law or otherwise, without our prior written consent. Any attempt by you to assign or transfer these Terms without such consent will be null and void. GWG Laboratories LLC may freely assign or transfer these Terms without restriction.
      </p>
    </section>

    <section>
      <h2>25. Entire Agreement</h2>
      <p>
        These Terms, together with the Privacy Policy and any other legal notices or agreements published by us on the Commercial Services, constitute the entire agreement between you and GWG Laboratories LLC concerning the Commercial Services and supersede all prior or contemporaneous communications, agreements, or understandings, whether oral or written.
      </p>
    </section>

    <section>
      <h2>26. Severability</h2>
      <p>
        If any provision of these Terms is found to be invalid, illegal, or unenforceable by a court of competent jurisdiction or arbitrator, such provision shall be enforced to the maximum extent permissible, and the remaining provisions of these Terms shall remain in full force and effect.
      </p>
    </section>

    <section>
      <h2>27. Notices</h2>
      <p>
        Any notices or other communications permitted or required under these Terms, including those regarding modifications to these Terms, will be in writing and given by us via email or by posting to the Services.
      </p>
    </section>

    <section>
      <h2>28. No Waiver</h2>
      <p>
        Our failure or delay in exercising any right, power, or privilege under these Terms shall not operate as a waiver thereof, nor shall any single or partial exercise preclude any other or further exercise.
      </p>
    </section>

    <section>
      <h2>29. Contact Information</h2>
      <p>If you have any questions about these Terms, please contact us at:</p>
      <div className="pub-legal-callout">
        <p><strong>Email:</strong> <a href="mailto:legal@gwglaboratories.com">legal@gwglaboratories.com</a></p>
        <p style={{ marginTop: '0.75rem' }}><strong>Corporate Mailing Address:</strong></p>
        <p>
          GWG Laboratories LLC<br />
          500 Westover Dr #37995<br />
          Sanford, NC 27330<br />
          United States
        </p>
        <p style={{ marginTop: '0.75rem' }}><strong>Registered Agent Address (Legal Notices Only):</strong></p>
        <p>
          H&amp;H Family Holdings LLC<br />
          8401 MAYLAND DR STE S<br />
          RICHMOND, VA 23294<br />
          United States
        </p>
      </div>
    </section>
  </LegalPage>
);
