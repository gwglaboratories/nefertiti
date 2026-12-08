# NEFERTITI SOVEREIGN AI PLATFORM
## User Guide & User Experience (UX) Documentation

---

**Document Class**: End-User & Product Management Operational Manual  
**Target Audience**: End-Users, Product Managers, & Business Stakeholders  
**Project Name**: Nefertiti Sovereign AI Ecosystem  
**Release Stage**: Alpha / Beta (Invitation-Only Preview)  
**Public Gateway**: [www.nefertitiai.com](https://www.nefertitiai.com)  
**Last Updated**: October 8, 2026  

---

## 1. Introduction & Overview

Welcome to the **Nefertiti Sovereign AI Platform**! Nefertiti is a next-generation, privacy-focused artificial intelligence platform designed for conversational chat, deep academic research, automated code generation, secret management, and real-time voice interaction.

### 🌟 Alpha / Beta Release Notice
During the current **Alpha / Beta Preview release**, all features—including multi-agent coding execution, deep research synthesis, and real-time voice—are **100% free and unconstrained** for invited participants. Paid billing and subscription management pages have been hidden to ensure a seamless testing experience.

---

## 2. Getting Started: Account Creation & Login

### Step 1: Accessing the Platform
Open your web browser and navigate to:
👉 **[https://www.nefertitiai.com](https://www.nefertitiai.com)**

### Step 2: Beta Invitation Code Requirement
Because Nefertiti is currently in an invitation-only release phase, registering an account or logging in via Google OAuth requires a valid **Beta Invitation Code** (e.g., `NEF-BETA-2026`).

- If you don't have a code, you can enter your email on the landing page or request one from your administrator.

### Step 3: Registration Options
You can sign up in two ways:

1. **Email & Password Registration**:
   - Click **Join Nefertiti** or **Get Started**.
   - Enter your **Beta Invitation Code**.
   - Choose a unique **Username** and enter your **Full Name** (optional).
   - Enter your **Email address** and set a secure **Password**.
   - Click **Create Account**.
   - *Email Verification*: Check your email inbox for a verification link sent via Amazon SES to activate your account.

2. **Google Single Sign-On (OAuth 2.0)**:
   - Click **Sign up with Google** / **Continue with Google**.
   - Enter your **Beta Invitation Code** when prompted.
   - Authorize with your Google Account for instant, secure access.

---

## 3. Main Dashboard & Chat Experience

Once logged in, you will arrive at the main **Nefertiti Dashboard**.

```
┌─────────────────────────────────────────────────────────────────────────────┐
│ ☰  [New Chat]      Nefertiti ID: Explorer       [ Link Project ]  (Settings)│
├─────────────────────────────────────────────────────────────────────────────┤
│                                                                             │
│                        💬 Conversational Chat Stream                        │
│                                                                             │
│                                                                             │
├─────────────────────────────────────────────────────────────────────────────┤
│  [ Instruct the Hive mind...                                ]  🔊 🎙️ 🚀     │
└─────────────────────────────────────────────────────────────────────────────┘
```

### Navigating the Interface:
1. **Sidebar Toggle (`☰`)**: Click the top-left panel icon to expand or collapse your conversation history sidebar.
2. **New Chat (`+ New Chat`)**: Click to start a fresh, clean chat thread.
3. **Chat Input Box (`Instruct the Hive mind...`)**: Type any question, instruction, or programming task, then press `Enter` or click the **Send** button (`🚀`).
4. **Speech Output Toggle (`🔊 / 🔇`)**: Turn spoken voice responses on or off for chat text.
5. **Real-Time Voice Button (`🎙️`)**: Launch the hands-free, real-time WebRTC voice assistant.

### Intelligent Query Processing (Tiers)
Nefertiti automatically classifies your requests behind the scenes to deliver the optimal response speed and quality:

- ⚡ **Instant Answers**: Simple greetings and basic questions respond in milliseconds.
- 📝 **Factual Summaries**: Concise, 1-paragraph summaries for quick reading.
- 🔬 **Deep Academic Synthesis**: Comprehensive research reports with citations from academic papers (arXiv) and factual knowledge bases.
- 🛠️ **Autonomous Agent Execution**: Multi-step engineering tasks, code refactoring, and infrastructure management performed by specialized AI subagents (*Mustafa*, *Jacque*, *Andor*, and *Coder Crew*).

---

## 4. Project Credential Vault (Linking Projects)

Nefertiti features a secure, integrated **Secret Vault** powered by Vaultwarden. This allows the AI to perform external tasks (like accessing APIs or deploying code) without exposing your private passwords or keys.

### Why Link a Project to a Chat Thread?
Linking a Project pre-approves the credentials stored inside that project folder for the active conversation session.

```
┌─────────────────────────────────────────────────────────────────────────────┐
│                          LINK PROJECT TO CHAT SESSION                        │
├─────────────────────────────────────────────────────────────────────────────┤
│ Select a project folder to grant pre-approved credential access to the AI:  │
│                                                                             │
│   • 📁 E-Commerce Redesign (3 Credentials)                                  │
│   • 📁 Cloud Infrastructure (2 Credentials)                                 │
│   • ⚪ No Project Linked (Default)                                           │
└─────────────────────────────────────────────────────────────────────────────┘
```

### How to Use Projects & Credentials:

1. **Linking a Project**:
   - In the top header of the chat dashboard, click **Link Project** (e.g., `Link Project (3)`).
   - Select your desired Project from the dropdown list.
   - The AI will now have permission to use the pre-approved API keys or logins in that project when executing background tasks.

2. **Managing Your Vault Credentials (`/credentials`)**:
   - Click your profile name in the top header and select **Vault Credentials**.
   - **Create New Project**: Click `+ Create Project` to create a new folder for your project assets.
   - **Add Login / Key**: Click `+ Add Login` or `+ Add API Key`. Fill in the service name, username, password, or API key, and assign it to a project.
   - **Copy & Reveal**: Easily search, copy, or toggle visibility (`👁️`) for any stored secret.

3. **Interactive Secret Requests in Chat**:
   - If you ask the AI to perform a task requiring a key that isn't saved yet (e.g., *"Deploy this service to AWS"*), the AI will ask you directly in chat: *"Please provide your AWS Access Key."*
   - Once you reply with the key, the AI automatically saves it safely into your linked Vaultwarden project and resumes the task without interruption.

---

## 5. Real-Time WebRTC Voice Assistant

Nefertiti includes a **100% real-time interactive voice mode** for natural, hands-free conversation.

### How to Start a Spoken Session:
1. Click the **Microphone icon (`🎙️`)** in the chat input bar.
2. A full-screen interactive voice portal will launch.
3. Simply speak naturally into your microphone.
4. Nefertiti will automatically detect when you stop speaking, process your query using low-latency neural speech recognition, and speak back using a natural female voice persona (*Kokoro*).
5. Click **End Session** at any time to return to the text dashboard.

---

## 6. Profile Settings & User Customization

To view or update your account details:

1. Click your name in the top-right header and select **Profile Settings** (or navigate to `/profile`).
2. **Profile Information**:
   - Update your **Full Name**.
   - Customize your **Bio** (*Tell the Hive about yourself...*).
3. **Nefertiti ID & Email**:
   - View your unique system user ID and registered email address.
4. Click **Save Changes** to synchronize your profile.

---

## 7. Security, Privacy & Data Isolation

- 🛡️ **Multi-Tenant Isolation**: Every project, chat thread, and credential saved in Nefertiti is tagged exclusively to your unique User ID. No other user can ever view or access your data.
- 🔐 **Post-Quantum Encrypted Transport**: Communications between your browser and the Nefertiti backend are encrypted using NIST FIPS 203 post-quantum algorithms (ML-KEM) and AES-256-GCM.
- 🔑 **Encrypted Vault Storage**: All integration secrets and API keys are stored in an encrypted disk vault using AES-256-GCM cipher protection.

---

## 8. Summary of User Workflow Quick-Reference

| Goal | Actions / Navigation |
|:---|:---|
| **Start a new conversation** | Click `+ New Chat` in the top header or sidebar. |
| **Ask a question or code task** | Type in the `Instruct the Hive mind...` box and press `Enter`. |
| **Enable hands-free voice mode** | Click the microphone icon `🎙️` in the input bar. |
| **Link API keys to current chat** | Click `Link Project` in the header bar and choose a project folder. |
| **Add a new API key / Password** | Open Profile Menu ➔ `Vault Credentials` ➔ Click `+ Add API Key`. |
| **Edit Name or Bio** | Open Profile Menu ➔ `Profile Settings` ➔ Edit and click `Save Changes`. |
| **Sign out of account** | Open Profile Menu ➔ Click `Sign out`. |

***

*Nefertiti Sovereign AI Platform — User Experience Documentation (v2.7)*
