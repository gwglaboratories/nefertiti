import React, { useState, useEffect } from 'react';
import { useNavigate } from 'react-router-dom';
import { motion, AnimatePresence } from 'framer-motion';
import {
  Shield, Key, Globe, Plus, Search, Lock, Unlock, Copy, Check, Eye, EyeOff,
  Trash2, Edit3, ArrowLeft, KeyRound, ExternalLink, ShieldCheck, Sparkles, Folder, FolderPlus,
  AlertTriangle, X
} from 'lucide-react';

import { CredentialStorageService } from '../services/credentialStorage.service';
import { VaultwardenSyncService } from '../services/vaultwardenSync.service';
import { sanitizeWebsiteUrl } from '../utils/security';
import type { CredentialItem, CredentialType, Project } from '../types/credential.types';
import { MasterPasswordModal } from './MasterPasswordModal';
import { CredentialModal } from './CredentialModal';
import { ProjectModal } from './ProjectModal';

export const Credentials: React.FC = () => {
  const navigate = useNavigate();

  // Vault state
  const [cryptoKey, setCryptoKey] = useState<CryptoKey | null>(null);
  const [hasVault, setHasVault] = useState<boolean>(false);
  const [masterModalMode, setMasterModalMode] = useState<'setup' | 'unlock' | 'change' | null>(null);

  // Data state
  const [items, setItems] = useState<CredentialItem[]>([]);
  const [projects, setProjects] = useState<Project[]>([]);

  // UI state
  const [activeVaultTab, setActiveVaultTab] = useState<'credentials' | 'projects'>('credentials');
  const [searchQuery, setSearchQuery] = useState('');
  const [selectedType, setSelectedType] = useState<CredentialType | 'all'>('all');
  const [selectedCategory, setSelectedCategory] = useState<string>('all');
  const [selectedProjectFilter, setSelectedProjectFilter] = useState<string>('all');

  // Modals
  const [isCredentialModalOpen, setIsCredentialModalOpen] = useState(false);
  const [editingItem, setEditingItem] = useState<CredentialItem | null>(null);
  const [isProjectModalOpen, setIsProjectModalOpen] = useState(false);
  const [editingProject, setEditingProject] = useState<Project | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<{
    type: 'credential' | 'project';
    id: string;
    title: string;
  } | null>(null);

  // Reveal states for passwords / secrets (by item ID)
  const [revealedFields, setRevealedFields] = useState<Record<string, boolean>>({});

  // Toast notification state
  const [toastMessage, setToastMessage] = useState<string | null>(null);

  const syncToVaultwarden = async (
    payloadItems: CredentialItem[],
    payloadProjects: Project[],
    deletedCredIds?: string[],
    deletedProjIds?: string[]
  ) => {
    try {
      const res = await VaultwardenSyncService.syncVaultToVaultwarden(
        {
          items: payloadItems,
          projects: payloadProjects,
        },
        deletedCredIds,
        deletedProjIds
      );
      if (res.success) {
        console.log(`Synced to Vaultwarden: ${res.syncedFolders} projects, ${res.syncedCiphers} credentials.`);
      }
    } catch (err) {
      console.warn('Vaultwarden sync error:', err);
    }
  };

  useEffect(() => {
    const vaultExists = CredentialStorageService.hasVault();
    setHasVault(vaultExists);

    const activeKey = CredentialStorageService.getActiveKey();
    if (activeKey) {
      setCryptoKey(activeKey);
      loadVaultData(activeKey);
      setMasterModalMode(null);
    } else if (vaultExists) {
      setMasterModalMode('unlock');
    } else {
      setMasterModalMode('setup');
    }

    const unsubscribe = CredentialStorageService.subscribe((key) => {
      setCryptoKey(key);
      if (key) {
        loadVaultData(key);
        setMasterModalMode(null);
      } else {
        setItems([]);
        setProjects([]);
      }
    });

    return unsubscribe;
  }, []);

  const showToast = (msg: string) => {
    setToastMessage(msg);
    setTimeout(() => {
      setToastMessage(null);
    }, 2500);
  };

  const loadVaultData = async (key: CryptoKey) => {
    let vault = await CredentialStorageService.loadVault(key);

    // Automatic bidirectional sync: pull remote Vaultwarden items & merge
    const remotePayload = await VaultwardenSyncService.pullVaultwardenToLocal();
    if (remotePayload) {
      vault = VaultwardenSyncService.mergeVaultPayloads(vault, remotePayload);
      await CredentialStorageService.saveVault(key, vault);
    }

    setItems(vault.items);
    setProjects(vault.projects);

    // Only push sync if items/projects exist to avoid pushing empty sync on fresh login
    if (vault.items.length > 0 || vault.projects.length > 0) {
      syncToVaultwarden(vault.items, vault.projects);
    }
  };

  const handleMasterPasswordSubmit = async (password: string, newPassword?: string) => {
    if (masterModalMode === 'setup') {
      const key = await CredentialStorageService.setupVault(password);
      setCryptoKey(key);
      setHasVault(true);
      await loadVaultData(key);
      setMasterModalMode(null);
      showToast('Vault created successfully!');
    } else if (masterModalMode === 'unlock') {
      const key = await CredentialStorageService.unlockVault(password);
      setCryptoKey(key);
      await loadVaultData(key);
      setMasterModalMode(null);
      showToast('Vault unlocked!');
    } else if (masterModalMode === 'change' && newPassword) {
      if (!cryptoKey) return;
      const newKey = await CredentialStorageService.changeMasterPassword(newPassword, { items, projects });
      setCryptoKey(newKey);
      setMasterModalMode(null);
      showToast('Master Password updated!');
    }
  };

  const handleLockVault = () => {
    CredentialStorageService.lockVault();
    setMasterModalMode('unlock');
    showToast('Vault locked');
  };

  const handleSaveCredential = async (credentialData: Partial<CredentialItem>) => {
    if (!cryptoKey) return;

    let updatedItems: CredentialItem[];
    const now = Date.now();

    if (credentialData.id) {
      updatedItems = items.map((item) =>
        item.id === credentialData.id
          ? ({ ...item, ...credentialData, updatedAt: now } as CredentialItem)
          : item
      );
    } else {
      const newItem: CredentialItem = {
        id: window.crypto.randomUUID(),
        type: credentialData.type || 'site',
        title: credentialData.title || 'Untitled',
        category: credentialData.category || 'General',
        projectId: credentialData.projectId,
        websiteUrl: credentialData.websiteUrl,
        username: credentialData.username,
        password: credentialData.password,
        apiKey: credentialData.apiKey,
        apiSecret: credentialData.apiSecret,
        notes: credentialData.notes,
        createdAt: now,
        updatedAt: now,
      };
      updatedItems = [newItem, ...items];
    }

    setItems(updatedItems);
    await CredentialStorageService.saveVault(cryptoKey, { items: updatedItems, projects });
    syncToVaultwarden(updatedItems, projects);
    showToast(credentialData.id ? 'Credential updated!' : 'Credential saved!');
  };

  const promptDeleteCredential = (item: CredentialItem) => {
    setDeleteTarget({
      type: 'credential',
      id: item.id,
      title: item.title,
    });
  };

  const promptDeleteProject = (project: Project) => {
    setDeleteTarget({
      type: 'project',
      id: project.id,
      title: project.name,
    });
  };

  const confirmDelete = async () => {
    if (!deleteTarget) return;
    const { type, id } = deleteTarget;
    setDeleteTarget(null);

    if (type === 'credential') {
      await handleDeleteCredential(id);
    } else if (type === 'project') {
      await handleDeleteProject(id);
    }
  };

  const handleDeleteCredential = async (id: string) => {
    if (!cryptoKey) return;

    const updatedItems = items.filter((item) => item.id !== id);
    // Also remove reference from projects
    const updatedProjects = projects.map((p) => ({
      ...p,
      credentialIds: p.credentialIds.filter((cid) => cid !== id),
    }));

    setItems(updatedItems);
    setProjects(updatedProjects);
    await CredentialStorageService.saveVault(cryptoKey, { items: updatedItems, projects: updatedProjects });
    syncToVaultwarden(updatedItems, updatedProjects, [id]);
    showToast('Credential deleted');
  };

  const handleSaveProject = async (projectData: Partial<Project>) => {
    if (!cryptoKey) return;

    let updatedProjects: Project[];
    const now = Date.now();

    if (projectData.id) {
      updatedProjects = projects.map((proj) =>
        proj.id === projectData.id
          ? ({ ...proj, ...projectData, updatedAt: now } as Project)
          : proj
      );
    } else {
      const newProj: Project = {
        id: window.crypto.randomUUID(),
        name: projectData.name || 'Untitled Project',
        description: projectData.description || '',
        credentialIds: projectData.credentialIds || [],
        color: projectData.color || '#d4af37',
        createdAt: now,
        updatedAt: now,
      };
      updatedProjects = [newProj, ...projects];
    }

    setProjects(updatedProjects);
    await CredentialStorageService.saveVault(cryptoKey, { items, projects: updatedProjects });
    syncToVaultwarden(items, updatedProjects);
    showToast(projectData.id ? 'Project updated!' : 'Project created!');
  };

  const handleDeleteProject = async (id: string) => {
    if (!cryptoKey) return;

    const updatedProjects = projects.filter((p) => p.id !== id);
    setProjects(updatedProjects);
    await CredentialStorageService.saveVault(cryptoKey, { items, projects: updatedProjects });
    syncToVaultwarden(items, updatedProjects, [], [id]);
    showToast('Project deleted');
  };

  const copyToClipboard = (text: string, label: string) => {
    CredentialStorageService.touchActivity();
    navigator.clipboard.writeText(text);
    const isSensitive = /password|key|secret/i.test(label);
    if (isSensitive) {
      showToast(`${label} copied (auto-clears in 30s)`);
      setTimeout(() => {
        if (navigator.clipboard?.readText) {
          navigator.clipboard
            .readText()
            .then((current) => {
              if (current === text) {
                return navigator.clipboard.writeText('');
              }
            })
            .catch(() => {
              // Clipboard read permission not granted; ignore
            });
        }
      }, 30000);
    } else {
      showToast(`${label} copied to clipboard!`);
    }
  };

  const toggleReveal = (id: string) => {
    CredentialStorageService.touchActivity();
    setRevealedFields((prev) => ({ ...prev, [id]: !prev[id] }));
  };

  const handleResetVault = () => {
    if (window.confirm('WARNING: This will permanently delete your local vault and all stored credentials and projects. Continue?')) {
      CredentialStorageService.resetVault();
      setCryptoKey(null);
      setItems([]);
      setProjects([]);
      setHasVault(false);
      setMasterModalMode('setup');
      showToast('Vault reset.');
    }
  };

  // Filtered Items
  const categories = Array.from(new Set(items.map((i) => i.category || 'General')));

  const filteredItems = items.filter((item) => {
    const matchesSearch =
      item.title.toLowerCase().includes(searchQuery.toLowerCase()) ||
      item.username?.toLowerCase().includes(searchQuery.toLowerCase()) ||
      item.websiteUrl?.toLowerCase().includes(searchQuery.toLowerCase()) ||
      item.category.toLowerCase().includes(searchQuery.toLowerCase());

    const matchesType = selectedType === 'all' || item.type === selectedType;
    const matchesCategory = selectedCategory === 'all' || item.category === selectedCategory;

    let matchesProject = true;
    if (selectedProjectFilter !== 'all') {
      const proj = projects.find((p) => p.id === selectedProjectFilter);
      matchesProject = proj ? proj.credentialIds.includes(item.id) : true;
    }

    return matchesSearch && matchesType && matchesCategory && matchesProject;
  });

  return (
    <div className="landing-root min-h-screen pb-12" style={{ minHeight: '100vh', backgroundColor: 'var(--bg)', paddingBottom: '3rem' }}>
      {/* Toast Notification */}
      <AnimatePresence>
        {toastMessage && (
          <motion.div
            initial={{ opacity: 0, y: -20 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -20 }}
            className="fixed top-5 right-5 z-50 px-4 py-2.5 rounded-xl bg-slate-900 text-white text-xs font-medium shadow-xl flex items-center gap-2 border border-gold/30"
            style={{
              position: 'fixed',
              top: '1.25rem',
              right: '1.25rem',
              zIndex: 50,
              padding: '0.65rem 1rem',
              borderRadius: '0.75rem',
              backgroundColor: '#0f172a',
              color: '#ffffff',
              fontSize: '0.85rem',
              boxShadow: '0 20px 25px -5px rgba(0, 0, 0, 0.3)',
              border: '1px solid rgba(212, 175, 55, 0.4)',
              display: 'flex',
              alignItems: 'center',
              gap: '0.5rem',
            }}
          >
            <Check size={16} className="text-gold" style={{ color: 'var(--gold)' }} />
            <span>{toastMessage}</span>
          </motion.div>
        )}
      </AnimatePresence>

      {/* Header */}
      <header className="backdrop-blur-md sticky top-0 z-30" style={{ borderBottom: '1px solid rgba(192, 253, 18, 0.2)', backgroundColor: 'rgba(18, 20, 29, 0.92)', backdropFilter: 'blur(14px)', position: 'sticky', top: 0, zIndex: 30 }}>
        <div className="max-w-7xl mx-auto px-4 sm:px-6 lg:px-8 h-16 flex items-center justify-between" style={{ maxWidth: '80rem', margin: '0 auto', padding: '0 1.5rem', height: '4rem', display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
          <div className="flex items-center gap-4">
            <button
              onClick={() => navigate('/dashboard')}
              className="p-2 rounded-xl transition-colors flex items-center justify-center cursor-pointer"
              style={{ padding: '0.5rem', borderRadius: '0.75rem', border: '1px solid rgba(192, 253, 18, 0.25)', backgroundColor: 'rgba(255, 255, 255, 0.04)', cursor: 'pointer', color: '#e2e8f0' }}
              title="Back to Dashboard"
            >
              <ArrowLeft size={18} />
            </button>
            <div className="flex items-center gap-2">
              <Shield className="text-gold-dark" size={24} style={{ color: 'var(--neon)' }} />
              <h1 className="text-xl font-bold text-gold-dark m-0" style={{ margin: 0, fontSize: '1.25rem', fontFamily: 'var(--serif)', color: 'var(--neon)' }}>
                Credential & Project Vault
              </h1>
            </div>
          </div>

          <div className="flex items-center gap-3">
            {cryptoKey ? (
              <>
                <div
                  className="px-3 py-1.5 rounded-xl text-xs font-semibold flex items-center gap-1.5"
                  style={{
                    padding: '0.4rem 0.75rem',
                    borderRadius: '0.75rem',
                    border: '1px solid rgba(16, 185, 129, 0.35)',
                    fontSize: '0.8rem',
                    color: '#34d399',
                    backgroundColor: 'rgba(16, 185, 129, 0.12)',
                    display: 'flex',
                    alignItems: 'center',
                    gap: '0.4rem',
                  }}
                  title="Vault automatically syncs with Vaultwarden in real-time"
                >
                  <ShieldCheck size={14} style={{ color: '#34d399' }} />
                  <span>Auto-Synced</span>
                </div>

                <button
                  onClick={() => setMasterModalMode('change')}
                  className="px-3 py-1.5 rounded-xl text-xs font-semibold transition-colors cursor-pointer flex items-center gap-1.5"
                  style={{ padding: '0.4rem 0.75rem', borderRadius: '0.75rem', border: '1px solid rgba(255, 255, 255, 0.15)', fontSize: '0.8rem', color: '#e2e8f0', backgroundColor: 'rgba(255, 255, 255, 0.06)', cursor: 'pointer', display: 'flex', alignItems: 'center', gap: '0.4rem' }}
                >
                  <KeyRound size={14} /> Change Password
                </button>

                <button
                  onClick={handleLockVault}
                  className="px-3 py-1.5 rounded-xl text-xs font-semibold transition-colors cursor-pointer flex items-center gap-1.5"
                  style={{ padding: '0.4rem 0.75rem', borderRadius: '0.75rem', border: '1px solid rgba(192, 253, 18, 0.35)', backgroundColor: 'rgba(192, 253, 18, 0.14)', fontSize: '0.8rem', color: 'var(--neon)', cursor: 'pointer', display: 'flex', alignItems: 'center', gap: '0.4rem' }}
                >
                  <Lock size={14} /> Lock Vault
                </button>
              </>
            ) : (
              <span className="text-xs font-semibold px-3 py-1 rounded-full flex items-center gap-1" style={{ padding: '0.25rem 0.75rem', borderRadius: '9999px', backgroundColor: 'rgba(255, 255, 255, 0.08)', border: '1px solid rgba(255, 255, 255, 0.12)', color: '#cbd5e1', fontSize: '0.75rem', display: 'flex', alignItems: 'center', gap: '0.25rem' }}>
                <Lock size={12} /> Locked
              </span>
            )}
          </div>
        </div>
      </header>

      {/* Main Content */}
      <main className="max-w-7xl mx-auto px-4 sm:px-6 lg:px-8 mt-6" style={{ maxWidth: '80rem', margin: '1.5rem auto 0 auto', padding: '0 1.5rem' }}>
        {!cryptoKey ? (
          /* Locked Hero View */
          <div className="text-center py-16 glass rounded-3xl p-8 max-w-md mx-auto" style={{ textAlign: 'center', padding: '4rem 2rem', borderRadius: '1.5rem', maxWidth: '28rem', margin: '3rem auto' }}>
            <div className="w-16 h-16 rounded-full bg-gold-muted border border-gold/30 text-gold-dark flex items-center justify-center mx-auto mb-4" style={{ width: '4rem', height: '4rem', borderRadius: '50%', backgroundColor: 'var(--neon-muted)', border: '1px solid rgba(192, 253, 18, 0.35)', color: 'var(--neon)', display: 'flex', alignItems: 'center', justifyContent: 'center', margin: '0 auto 1rem auto' }}>
              <ShieldCheck size={32} />
            </div>
            <h2 className="text-2xl font-bold mb-2" style={{ fontSize: '1.5rem', fontFamily: 'var(--serif)', color: 'var(--neon)', marginBottom: '0.5rem' }}>
              Vault Locked
            </h2>
            <p className="text-sm mb-6" style={{ fontSize: '0.9rem', color: '#94a3b8', marginBottom: '1.5rem' }}>
              Your credentials & projects are encrypted locally with AES-256 and Argon2id key derivation.
            </p>
            <button
              onClick={() => setMasterModalMode(hasVault ? 'unlock' : 'setup')}
              className="px-6 py-3 rounded-2xl font-semibold text-sm shadow-lg hover:scale-105 transition-transform border-none cursor-pointer flex items-center justify-center gap-2 mx-auto"
              style={{
                padding: '0.75rem 1.5rem',
                borderRadius: '1rem',
                backgroundColor: '#c0fd12',
                color: '#08090d',
                fontSize: '0.9rem',
                fontWeight: 700,
                border: 'none',
                cursor: 'pointer',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                gap: '0.5rem',
                margin: '0 auto',
                boxShadow: '0 0 20px rgba(192, 253, 18, 0.25)',
              }}
            >
              <Unlock size={18} /> {hasVault ? 'Unlock Vault' : 'Setup Master Password'}
            </button>
          </div>
        ) : (
          /* Unlocked Vault View */
          <div>
            {/* Top View Selector Tabs (Credentials vs Projects) */}
            <div className="flex items-center justify-between mb-6 pb-3" style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: '1.5rem', borderBottom: '1px solid rgba(192, 253, 18, 0.2)', paddingBottom: '0.75rem' }}>
              <div className="flex items-center gap-3">
                <button
                  onClick={() => setActiveVaultTab('credentials')}
                  className="flex items-center gap-2 px-4 py-2 rounded-xl text-sm font-bold border-none cursor-pointer transition-all"
                  style={{
                    display: 'flex',
                    alignItems: 'center',
                    gap: '0.5rem',
                    padding: '0.5rem 1rem',
                    borderRadius: '0.75rem',
                    fontSize: '0.875rem',
                    fontWeight: 700,
                    backgroundColor: activeVaultTab === 'credentials' ? '#c0fd12' : 'rgba(255, 255, 255, 0.06)',
                    color: activeVaultTab === 'credentials' ? '#08090d' : '#cbd5e1',
                    border: activeVaultTab === 'credentials' ? '1px solid #c0fd12' : '1px solid rgba(255, 255, 255, 0.1)',
                    cursor: 'pointer',
                  }}
                >
                  <Key size={16} /> Credentials ({items.length})
                </button>
                <button
                  onClick={() => setActiveVaultTab('projects')}
                  className="flex items-center gap-2 px-4 py-2 rounded-xl text-sm font-bold border-none cursor-pointer transition-all"
                  style={{
                    display: 'flex',
                    alignItems: 'center',
                    gap: '0.5rem',
                    padding: '0.5rem 1rem',
                    borderRadius: '0.75rem',
                    fontSize: '0.875rem',
                    fontWeight: 700,
                    backgroundColor: activeVaultTab === 'projects' ? '#c0fd12' : 'rgba(255, 255, 255, 0.06)',
                    color: activeVaultTab === 'projects' ? '#08090d' : '#cbd5e1',
                    border: activeVaultTab === 'projects' ? '1px solid #c0fd12' : '1px solid rgba(255, 255, 255, 0.1)',
                    cursor: 'pointer',
                  }}
                >
                  <Folder size={16} /> Projects ({projects.length})
                </button>
              </div>

              <div>
                {activeVaultTab === 'credentials' ? (
                  <button
                    onClick={() => {
                      setEditingItem(null);
                      setIsCredentialModalOpen(true);
                    }}
                    className="px-4 py-2 rounded-xl font-semibold text-xs shadow-md hover:shadow-lg transition-all border-none cursor-pointer flex items-center gap-1.5"
                    style={{
                      padding: '0.5rem 1rem',
                      borderRadius: '0.75rem',
                      backgroundColor: '#c0fd12',
                      color: '#08090d',
                      fontSize: '0.8rem',
                      fontWeight: 700,
                      border: 'none',
                      cursor: 'pointer',
                      display: 'flex',
                      alignItems: 'center',
                      gap: '0.35rem',
                    }}
                  >
                    <Plus size={16} /> Add Credential
                  </button>
                ) : (
                  <button
                    onClick={() => {
                      setEditingProject(null);
                      setIsProjectModalOpen(true);
                    }}
                    className="px-4 py-2 rounded-xl font-semibold text-xs shadow-md hover:shadow-lg transition-all border-none cursor-pointer flex items-center gap-1.5"
                    style={{
                      padding: '0.5rem 1rem',
                      borderRadius: '0.75rem',
                      backgroundColor: '#c0fd12',
                      color: '#08090d',
                      fontSize: '0.8rem',
                      fontWeight: 700,
                      border: 'none',
                      cursor: 'pointer',
                      display: 'flex',
                      alignItems: 'center',
                      gap: '0.35rem',
                    }}
                  >
                    <FolderPlus size={16} /> Create Project
                  </button>
                )}
              </div>
            </div>

            {/* TAB 1: Credentials View */}
            {activeVaultTab === 'credentials' && (
              <div>
                {/* Search & Filters */}
                <div className="flex flex-col md:flex-row items-center justify-between gap-4 mb-6" style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', justifyContent: 'space-between', gap: '1rem', marginBottom: '1.5rem' }}>
                  <div className="relative w-full md:w-80" style={{ position: 'relative', width: '100%', maxWidth: '20rem' }}>
                    <Search size={18} className="absolute left-3 top-3 text-slate-400" style={{ position: 'absolute', left: '0.75rem', top: '0.7rem', color: '#94a3b8' }} />
                    <input
                      type="text"
                      value={searchQuery}
                      onChange={(e) => setSearchQuery(e.target.value)}
                      placeholder="Search credentials..."
                      className="w-full pl-10 pr-4 py-2 rounded-2xl text-sm focus:outline-none shadow-sm"
                      style={{ width: '100%', padding: '0.55rem 1rem 0.55rem 2.5rem', borderRadius: '1rem', border: '1px solid rgba(192, 253, 18, 0.25)', backgroundColor: 'rgba(18, 20, 29, 0.9)', color: '#f8fafc', fontSize: '0.875rem', outline: 'none', boxSizing: 'border-box' }}
                    />
                  </div>

                  <div className="flex flex-wrap items-center gap-2" style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: '0.5rem' }}>
                    {projects.length > 0 && (
                      <select
                        value={selectedProjectFilter}
                        onChange={(e) => setSelectedProjectFilter(e.target.value)}
                        className="px-3 py-1.5 rounded-xl text-xs font-medium outline-none"
                        style={{ padding: '0.35rem 0.75rem', borderRadius: '0.75rem', border: '1px solid rgba(255, 255, 255, 0.14)', backgroundColor: '#12141d', fontSize: '0.8rem', color: '#e2e8f0', outline: 'none' }}
                      >
                        <option value="all" style={{ backgroundColor: '#12141d', color: '#f8fafc' }}>All Projects</option>
                        {projects.map((p) => (
                          <option key={p.id} value={p.id} style={{ backgroundColor: '#12141d', color: '#f8fafc' }}>{p.name}</option>
                        ))}
                      </select>
                    )}

                    {categories.length > 0 && (
                      <select
                        value={selectedCategory}
                        onChange={(e) => setSelectedCategory(e.target.value)}
                        className="px-3 py-1.5 rounded-xl text-xs font-medium outline-none"
                        style={{ padding: '0.35rem 0.75rem', borderRadius: '0.75rem', border: '1px solid rgba(255, 255, 255, 0.14)', backgroundColor: '#12141d', fontSize: '0.8rem', color: '#e2e8f0', outline: 'none' }}
                      >
                        <option value="all" style={{ backgroundColor: '#12141d', color: '#f8fafc' }}>All Categories</option>
                        {categories.map((cat) => (
                          <option key={cat} value={cat} style={{ backgroundColor: '#12141d', color: '#f8fafc' }}>{cat}</option>
                        ))}
                      </select>
                    )}

                    <button
                      onClick={handleResetVault}
                      className="px-3 py-1.5 rounded-xl text-xs transition-colors border-none bg-transparent cursor-pointer flex items-center gap-1"
                      style={{ padding: '0.35rem 0.75rem', borderRadius: '0.75rem', color: '#f87171', border: '1px solid rgba(239, 68, 68, 0.25)', backgroundColor: 'rgba(239, 68, 68, 0.08)', cursor: 'pointer', fontSize: '0.75rem', display: 'flex', alignItems: 'center', gap: '0.25rem' }}
                      title="Reset local vault"
                    >
                      <Trash2 size={13} /> Reset Vault
                    </button>
                  </div>
                </div>

                {/* Filter Type Pills */}
                <div className="flex items-center gap-2 mb-6" style={{ display: 'flex', alignItems: 'center', gap: '0.5rem', marginBottom: '1.5rem' }}>
                  <button
                    onClick={() => setSelectedType('all')}
                    className="px-4 py-1.5 rounded-xl text-xs font-semibold border-none cursor-pointer transition-all"
                    style={{ padding: '0.4rem 1rem', borderRadius: '0.75rem', fontSize: '0.8rem', fontWeight: 700, backgroundColor: selectedType === 'all' ? '#c0fd12' : 'rgba(255, 255, 255, 0.06)', color: selectedType === 'all' ? '#08090d' : '#cbd5e1', border: selectedType === 'all' ? '1px solid #c0fd12' : '1px solid rgba(255, 255, 255, 0.1)', cursor: 'pointer' }}
                  >
                    All ({items.length})
                  </button>
                  <button
                    onClick={() => setSelectedType('site')}
                    className="px-4 py-1.5 rounded-xl text-xs font-semibold border-none cursor-pointer transition-all flex items-center gap-1.5"
                    style={{ padding: '0.4rem 1rem', borderRadius: '0.75rem', fontSize: '0.8rem', fontWeight: 700, backgroundColor: selectedType === 'site' ? '#c0fd12' : 'rgba(255, 255, 255, 0.06)', color: selectedType === 'site' ? '#08090d' : '#cbd5e1', border: selectedType === 'site' ? '1px solid #c0fd12' : '1px solid rgba(255, 255, 255, 0.1)', cursor: 'pointer', display: 'flex', alignItems: 'center', gap: '0.35rem' }}
                  >
                    <Globe size={14} /> Site Logins ({items.filter((i) => i.type === 'site').length})
                  </button>
                  <button
                    onClick={() => setSelectedType('api_key')}
                    className="px-4 py-1.5 rounded-xl text-xs font-semibold border-none cursor-pointer transition-all flex items-center gap-1.5"
                    style={{ padding: '0.4rem 1rem', borderRadius: '0.75rem', fontSize: '0.8rem', fontWeight: 700, backgroundColor: selectedType === 'api_key' ? '#c0fd12' : 'rgba(255, 255, 255, 0.06)', color: selectedType === 'api_key' ? '#08090d' : '#cbd5e1', border: selectedType === 'api_key' ? '1px solid #c0fd12' : '1px solid rgba(255, 255, 255, 0.1)', cursor: 'pointer', display: 'flex', alignItems: 'center', gap: '0.35rem' }}
                  >
                    <Key size={14} /> API Keys ({items.filter((i) => i.type === 'api_key').length})
                  </button>
                </div>

                {/* Cards Grid */}
                {filteredItems.length === 0 ? (
                  <div className="text-center py-12 glass rounded-3xl p-8" style={{ textAlign: 'center', padding: '3rem 1.5rem', borderRadius: '1.5rem' }}>
                    <Sparkles size={36} className="mx-auto text-gold mb-3" style={{ margin: '0 auto 0.75rem auto', color: 'var(--neon)' }} />
                    <h3 className="text-lg font-bold m-0" style={{ margin: 0, fontSize: '1.1rem', color: '#f8fafc' }}>
                      No Credentials Found
                    </h3>
                    <p className="text-xs mt-1 mb-4" style={{ fontSize: '0.85rem', color: '#94a3b8', margin: '0.25rem 0 1rem 0' }}>
                      {items.length === 0
                        ? 'Your vault is currently empty. Click "Add Credential" to store site logins or API keys.'
                        : 'No credentials match your current search or filter.'}
                    </p>
                  </div>
                ) : (
                  <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-5" style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(20rem, 1fr))', gap: '1.25rem' }}>
                    {filteredItems.map((item) => {
                      const isRevealed = !!revealedFields[item.id];
                      const assignedProjects = projects.filter((p) => p.credentialIds.includes(item.id));

                      return (
                        <motion.div
                          key={item.id}
                          initial={{ opacity: 0, y: 10 }}
                          animate={{ opacity: 1, y: 0 }}
                          className="glass rounded-2xl p-5 flex flex-col justify-between transition-all shadow-sm hover:shadow-md"
                          style={{ borderRadius: '1.25rem', padding: '1.25rem', border: '1px solid rgba(192, 253, 18, 0.22)', display: 'flex', flexDirection: 'column', justifyContent: 'space-between' }}
                        >
                          <div>
                            <div className="flex items-start justify-between mb-3" style={{ display: 'flex', alignItems: 'flex-start', justifyContent: 'space-between', marginBottom: '0.75rem' }}>
                              <div className="flex items-center gap-3">
                                <div className="w-10 h-10 rounded-xl flex items-center justify-center shrink-0" style={{ width: '2.5rem', height: '2.5rem', borderRadius: '0.75rem', backgroundColor: 'var(--neon-muted)', border: '1px solid rgba(192, 253, 18, 0.3)', color: 'var(--neon)', display: 'flex', alignItems: 'center', justifyContent: 'center' }}>
                                  {item.type === 'site' ? <Globe size={20} /> : <Key size={20} />}
                                </div>
                                <div>
                                  <h4 className="text-base font-bold m-0 truncate" style={{ margin: 0, fontSize: '1rem', fontWeight: 700, color: '#f8fafc' }}>
                                    {item.title}
                                  </h4>
                                  <div className="flex items-center gap-1 mt-0.5" style={{ display: 'flex', alignItems: 'center', gap: '0.25rem', flexWrap: 'wrap' }}>
                                    <span className="inline-block text-[10px] px-2 py-0.5 rounded font-medium" style={{ fontSize: '10px', padding: '0.1rem 0.4rem', borderRadius: '0.25rem', backgroundColor: 'rgba(255, 255, 255, 0.08)', color: '#cbd5e1' }}>
                                      {item.category}
                                    </span>
                                    {assignedProjects.map((p) => (
                                      <span key={p.id} className="inline-block text-[10px] px-1.5 py-0.5 rounded font-bold text-white" style={{ fontSize: '9px', padding: '0.1rem 0.35rem', borderRadius: '0.25rem', backgroundColor: p.color || 'var(--gold-dark)', color: '#08090d' }}>
                                        {p.name}
                                      </span>
                                    ))}
                                  </div>
                                </div>
                              </div>

                              <div className="flex items-center gap-1" style={{ display: 'flex', alignItems: 'center', gap: '0.25rem' }}>
                                <button
                                  onClick={() => {
                                    setEditingItem(item);
                                    setIsCredentialModalOpen(true);
                                  }}
                                  className="p-1.5 rounded-lg border-none bg-transparent cursor-pointer"
                                  style={{ padding: '0.35rem', borderRadius: '0.5rem', border: 'none', background: 'transparent', color: '#94a3b8', cursor: 'pointer' }}
                                  title="Edit Credential"
                                >
                                  <Edit3 size={15} />
                                </button>
                                <button
                                  onClick={() => promptDeleteCredential(item)}
                                  className="p-1.5 rounded-lg border-none bg-transparent cursor-pointer"
                                  style={{ padding: '0.35rem', borderRadius: '0.5rem', border: 'none', background: 'transparent', color: '#94a3b8', cursor: 'pointer' }}
                                  title="Delete Credential"
                                >
                                  <Trash2 size={15} />
                                </button>
                              </div>
                            </div>

                            {/* Credential details */}
                            {item.type === 'site' ? (
                              <div className="space-y-2 mt-4 text-xs" style={{ marginTop: '1rem', fontSize: '0.85rem' }}>
                                {item.websiteUrl && (
                                  <div className="flex items-center justify-between mb-1" style={{ display: 'flex', justifyContent: 'space-between', color: '#94a3b8', marginBottom: '0.25rem' }}>
                                    <span className="font-medium">Website</span>
                                    <a
                                      href={sanitizeWebsiteUrl(item.websiteUrl)}
                                      target="_blank"
                                      rel="noopener noreferrer"
                                      className="hover:underline flex items-center gap-1 no-underline"
                                      style={{ color: 'var(--neon)', textDecoration: 'none', display: 'flex', alignItems: 'center', gap: '0.25rem' }}
                                    >
                                      Visit <ExternalLink size={12} />
                                    </a>
                                  </div>
                                )}

                                {item.username && (
                                  <div className="p-2 rounded-xl flex items-center justify-between gap-2" style={{ padding: '0.5rem', borderRadius: '0.75rem', backgroundColor: 'rgba(255, 255, 255, 0.04)', border: '1px solid rgba(255, 255, 255, 0.08)', display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
                                    <div className="truncate">
                                      <span className="block text-[10px] font-semibold uppercase" style={{ fontSize: '10px', color: '#94a3b8', textTransform: 'uppercase' }}>Username</span>
                                      <span className="font-medium" style={{ color: '#f8fafc', fontWeight: 500 }}>{item.username}</span>
                                    </div>
                                    <button
                                      onClick={() => copyToClipboard(item.username!, 'Username')}
                                      className="p-1 rounded border-none bg-transparent cursor-pointer shrink-0"
                                      style={{ padding: '0.25rem', border: 'none', background: 'transparent', color: '#94a3b8', cursor: 'pointer' }}
                                      title="Copy Username"
                                    >
                                      <Copy size={14} />
                                    </button>
                                  </div>
                                )}

                                {item.password && (
                                  <div className="p-2 rounded-xl flex items-center justify-between gap-2 mt-2" style={{ padding: '0.5rem', borderRadius: '0.75rem', backgroundColor: 'rgba(255, 255, 255, 0.04)', border: '1px solid rgba(255, 255, 255, 0.08)', display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginTop: '0.5rem' }}>
                                    <div className="truncate pr-2">
                                      <span className="block text-[10px] font-semibold uppercase" style={{ fontSize: '10px', color: '#94a3b8', textTransform: 'uppercase' }}>Password</span>
                                      <span className="font-mono" style={{ color: '#f8fafc', fontFamily: 'var(--mono)' }}>
                                        {isRevealed ? item.password : '••••••••••••'}
                                      </span>
                                    </div>
                                    <div className="flex items-center gap-1 shrink-0" style={{ display: 'flex', alignItems: 'center', gap: '0.25rem' }}>
                                      <button
                                        onClick={() => toggleReveal(item.id)}
                                        className="p-1 rounded text-slate-400 hover:text-slate-600 border-none bg-transparent cursor-pointer"
                                        style={{ padding: '0.25rem', border: 'none', background: 'transparent', color: '#94a3b8', cursor: 'pointer' }}
                                        title={isRevealed ? 'Hide Password' : 'Show Password'}
                                      >
                                        {isRevealed ? <EyeOff size={14} /> : <Eye size={14} />}
                                      </button>
                                      <button
                                        onClick={() => copyToClipboard(item.password!, 'Password')}
                                        className="p-1 rounded text-slate-400 hover:text-slate-600 border-none bg-transparent cursor-pointer"
                                        style={{ padding: '0.25rem', border: 'none', background: 'transparent', color: '#94a3b8', cursor: 'pointer' }}
                                        title="Copy Password"
                                      >
                                        <Copy size={14} />
                                      </button>
                                    </div>
                                  </div>
                                )}
                              </div>
                            ) : (
                              <div className="space-y-2 mt-4 text-xs" style={{ marginTop: '1rem', fontSize: '0.85rem' }}>
                                {item.apiKey && (
                                  <div className="p-2 rounded-xl flex items-center justify-between gap-2" style={{ padding: '0.5rem', borderRadius: '0.75rem', backgroundColor: 'rgba(255, 255, 255, 0.04)', border: '1px solid rgba(255, 255, 255, 0.08)', display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
                                    <div className="truncate pr-2">
                                      <span className="block text-[10px] font-semibold uppercase" style={{ fontSize: '10px', color: '#94a3b8', textTransform: 'uppercase' }}>API Key</span>
                                      <span className="font-mono truncate" style={{ color: '#f8fafc', fontFamily: 'var(--mono)' }}>
                                        {isRevealed
                                          ? item.apiKey
                                          : `${item.apiKey.substring(0, 6)}...${item.apiKey.substring(item.apiKey.length - 4)}`}
                                      </span>
                                    </div>
                                    <div className="flex items-center gap-1 shrink-0" style={{ display: 'flex', alignItems: 'center', gap: '0.25rem' }}>
                                      <button
                                        onClick={() => toggleReveal(item.id)}
                                        className="p-1 rounded border-none bg-transparent cursor-pointer"
                                        style={{ padding: '0.25rem', border: 'none', background: 'transparent', color: '#94a3b8', cursor: 'pointer' }}
                                        title={isRevealed ? 'Hide Key' : 'Show Key'}
                                      >
                                        {isRevealed ? <EyeOff size={14} /> : <Eye size={14} />}
                                      </button>
                                      <button
                                        onClick={() => copyToClipboard(item.apiKey!, 'API Key')}
                                        className="p-1 rounded border-none bg-transparent cursor-pointer"
                                        style={{ padding: '0.25rem', border: 'none', background: 'transparent', color: '#94a3b8', cursor: 'pointer' }}
                                        title="Copy API Key"
                                      >
                                        <Copy size={14} />
                                      </button>
                                    </div>
                                  </div>
                                )}

                                {item.apiSecret && (
                                  <div className="p-2 rounded-xl flex items-center justify-between gap-2 mt-2" style={{ padding: '0.5rem', borderRadius: '0.75rem', backgroundColor: 'rgba(255, 255, 255, 0.04)', border: '1px solid rgba(255, 255, 255, 0.08)', display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginTop: '0.5rem' }}>
                                    <div className="truncate pr-2">
                                      <span className="block text-[10px] font-semibold uppercase" style={{ fontSize: '10px', color: '#94a3b8', textTransform: 'uppercase' }}>API Secret</span>
                                      <span className="font-mono" style={{ color: '#f8fafc', fontFamily: 'var(--mono)' }}>
                                        {isRevealed ? item.apiSecret : '••••••••••••'}
                                      </span>
                                    </div>
                                    <div className="flex items-center gap-1 shrink-0" style={{ display: 'flex', alignItems: 'center', gap: '0.25rem' }}>
                                      <button
                                        onClick={() => toggleReveal(item.id)}
                                        className="p-1 rounded border-none bg-transparent cursor-pointer"
                                        style={{ padding: '0.25rem', border: 'none', background: 'transparent', color: '#94a3b8', cursor: 'pointer' }}
                                        title={isRevealed ? 'Hide Secret' : 'Show Secret'}
                                      >
                                        {isRevealed ? <EyeOff size={14} /> : <Eye size={14} />}
                                      </button>
                                      <button
                                        onClick={() => copyToClipboard(item.apiSecret!, 'API Secret')}
                                        className="p-1 rounded border-none bg-transparent cursor-pointer"
                                        style={{ padding: '0.25rem', border: 'none', background: 'transparent', color: '#94a3b8', cursor: 'pointer' }}
                                        title="Copy API Secret"
                                      >
                                        <Copy size={14} />
                                      </button>
                                    </div>
                                  </div>
                                )}
                              </div>
                            )}

                            {item.notes && (
                              <div className="mt-3 pt-2 text-xs italic" style={{ marginTop: '0.75rem', paddingTop: '0.5rem', borderTop: '1px solid rgba(255, 255, 255, 0.08)', fontSize: '0.75rem', color: '#94a3b8', fontStyle: 'italic' }}>
                                "{item.notes}"
                              </div>
                            )}
                          </div>
                        </motion.div>
                      );
                    })}
                  </div>
                )}
              </div>
            )}

            {/* TAB 2: Projects View */}
            {activeVaultTab === 'projects' && (
              <div>
                {projects.length === 0 ? (
                  <div className="text-center py-12 glass rounded-3xl p-8" style={{ textAlign: 'center', padding: '3rem 1.5rem', borderRadius: '1.5rem' }}>
                    <Folder className="mx-auto text-gold mb-3" size={36} style={{ margin: '0 auto 0.75rem auto', color: 'var(--neon)' }} />
                    <h3 className="text-lg font-bold m-0" style={{ margin: 0, fontSize: '1.1rem', color: '#f8fafc' }}>
                      No Projects Created Yet
                    </h3>
                    <p className="text-xs mt-1 mb-4" style={{ fontSize: '0.85rem', color: '#94a3b8', margin: '0.25rem 0 1rem 0' }}>
                      Create a Project to bundle site logins and API keys. Linking a chat thread to a Project automatically preapproves all its credentials for AI execution.
                    </p>
                    <button
                      onClick={() => {
                        setEditingProject(null);
                        setIsProjectModalOpen(true);
                      }}
                      className="px-5 py-2.5 rounded-2xl font-semibold text-xs shadow-md border-none cursor-pointer inline-flex items-center gap-1.5"
                      style={{ padding: '0.6rem 1.25rem', borderRadius: '1rem', backgroundColor: '#c0fd12', color: '#08090d', fontSize: '0.85rem', fontWeight: 700, border: 'none', cursor: 'pointer', display: 'inline-flex', alignItems: 'center', gap: '0.4rem' }}
                    >
                      <FolderPlus size={16} /> Create First Project
                    </button>
                  </div>
                ) : (
                  <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-5" style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(20rem, 1fr))', gap: '1.25rem' }}>
                    {projects.map((proj) => {
                      const projectCreds = items.filter((i) => proj.credentialIds.includes(i.id));

                      return (
                        <motion.div
                          key={proj.id}
                          initial={{ opacity: 0, y: 10 }}
                          animate={{ opacity: 1, y: 0 }}
                          className="glass rounded-2xl p-5 flex flex-col justify-between transition-all shadow-sm"
                          style={{ borderRadius: '1.25rem', padding: '1.25rem', border: '1px solid rgba(192, 253, 18, 0.22)', display: 'flex', flexDirection: 'column', justifyContent: 'space-between' }}
                        >
                          <div>
                            <div className="flex items-start justify-between mb-3" style={{ display: 'flex', alignItems: 'flex-start', justifyContent: 'space-between', marginBottom: '0.75rem' }}>
                              <div className="flex items-center gap-3">
                                <div className="w-10 h-10 rounded-xl flex items-center justify-center shrink-0" style={{ width: '2.5rem', height: '2.5rem', borderRadius: '0.75rem', backgroundColor: proj.color || '#c0fd12', color: '#08090d', display: 'flex', alignItems: 'center', justifyContent: 'center' }}>
                                  <Folder size={20} />
                                </div>
                                <div>
                                  <h4 className="text-base font-bold m-0 truncate" style={{ margin: 0, fontSize: '1rem', fontWeight: 700, color: '#f8fafc' }}>
                                    {proj.name}
                                  </h4>
                                  <span className="inline-block text-[10px] px-2 py-0.5 rounded font-bold mt-0.5" style={{ fontSize: '10px', padding: '0.1rem 0.4rem', borderRadius: '0.25rem', backgroundColor: 'var(--neon-muted)', color: 'var(--neon)', fontWeight: 700 }}>
                                    {proj.credentialIds.length} Assigned Credentials
                                  </span>
                                </div>
                              </div>

                              <div className="flex items-center gap-1" style={{ display: 'flex', alignItems: 'center', gap: '0.25rem' }}>
                                <button
                                  onClick={() => {
                                    setEditingProject(proj);
                                    setIsProjectModalOpen(true);
                                  }}
                                  className="p-1.5 rounded-lg border-none bg-transparent cursor-pointer"
                                  style={{ padding: '0.35rem', borderRadius: '0.5rem', border: 'none', background: 'transparent', color: '#94a3b8', cursor: 'pointer' }}
                                  title="Edit Project"
                                >
                                  <Edit3 size={15} />
                                </button>
                                <button
                                  onClick={() => promptDeleteProject(proj)}
                                  className="p-1.5 rounded-lg border-none bg-transparent cursor-pointer"
                                  style={{ padding: '0.35rem', borderRadius: '0.5rem', border: 'none', background: 'transparent', color: '#94a3b8', cursor: 'pointer' }}
                                  title="Delete Project"
                                >
                                  <Trash2 size={15} />
                                </button>
                              </div>
                            </div>

                            {proj.description && (
                              <p className="text-xs mb-3" style={{ fontSize: '0.8rem', color: '#94a3b8', marginBottom: '0.75rem' }}>
                                {proj.description}
                              </p>
                            )}

                            <div className="mt-3 pt-3" style={{ marginTop: '0.75rem', paddingTop: '0.75rem', borderTop: '1px solid rgba(255, 255, 255, 0.08)' }}>
                              <span className="block text-[10px] font-bold uppercase mb-1.5" style={{ fontSize: '10px', color: '#94a3b8', textTransform: 'uppercase', marginBottom: '0.35rem', display: 'block' }}>
                                Preapproved Credentials
                              </span>
                              {projectCreds.length === 0 ? (
                                <span className="text-xs italic" style={{ fontSize: '0.75rem', color: '#64748b', fontStyle: 'italic' }}>No credentials assigned.</span>
                              ) : (
                                <div className="space-y-1" style={{ display: 'flex', flexDirection: 'column', gap: '0.25rem' }}>
                                  {projectCreds.map((c) => (
                                    <div key={c.id} className="flex items-center justify-between text-xs px-2 py-1 rounded" style={{ padding: '0.25rem 0.5rem', borderRadius: '0.375rem', backgroundColor: 'rgba(255, 255, 255, 0.04)', border: '1px solid rgba(255, 255, 255, 0.08)', display: 'flex', alignItems: 'center', justifyContent: 'space-between', fontSize: '0.75rem' }}>
                                      <span className="font-semibold truncate" style={{ color: '#e2e8f0', fontWeight: 600 }}>{c.title}</span>
                                      <span className="text-[10px] uppercase" style={{ fontSize: '9px', color: '#94a3b8' }}>{c.type === 'site' ? 'Login' : 'API Key'}</span>
                                    </div>
                                  ))}
                                </div>
                              )}
                            </div>
                          </div>
                        </motion.div>
                      );
                    })}
                  </div>
                )}
              </div>
            )}
          </div>
        )}
      </main>

      {/* Master Password Modal */}
      {masterModalMode && (
        <MasterPasswordModal
          mode={masterModalMode}
          isOpen={true}
          onClose={masterModalMode === 'change' ? () => setMasterModalMode(null) : undefined}
          onSubmit={handleMasterPasswordSubmit}
        />
      )}

      {/* Credential Modal (Add/Edit) */}
      <CredentialModal
        isOpen={isCredentialModalOpen}
        onClose={() => setIsCredentialModalOpen(false)}
        onSave={handleSaveCredential}
        initialItem={editingItem}
      />

      {/* Project Modal (Create/Edit) */}
      <ProjectModal
        isOpen={isProjectModalOpen}
        onClose={() => setIsProjectModalOpen(false)}
        onSave={handleSaveProject}
        initialProject={editingProject}
        availableCredentials={items}
      />

      {/* Delete Confirmation Modal */}
      <AnimatePresence>
        {deleteTarget && (
          <div style={{
            position: 'fixed',
            inset: 0,
            zIndex: 100,
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            padding: '1rem',
            backgroundColor: 'rgba(0, 0, 0, 0.65)',
            backdropFilter: 'blur(8px)'
          }}>
            <motion.div
              initial={{ opacity: 0, scale: 0.9, y: 15 }}
              animate={{ opacity: 1, scale: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.9, y: 15 }}
              transition={{ type: 'spring', damping: 25, stiffness: 350 }}
              style={{
                position: 'relative',
                width: '100%',
                maxWidth: '26rem',
                borderRadius: '1.25rem',
                backgroundColor: '#12141d',
                padding: '1.5rem',
                boxShadow: '0 25px 50px -12px rgba(0, 0, 0, 0.75)',
                border: '1px solid rgba(239, 68, 68, 0.35)',
                overflow: 'hidden'
              }}
            >
              <div style={{ position: 'absolute', top: 0, left: 0, right: 0, height: '4px', background: 'linear-gradient(90deg, #ef4444 0%, #dc2626 100%)' }} />

              <div style={{ display: 'flex', alignItems: 'flex-start', gap: '1rem', marginBottom: '1.25rem' }}>
                <div style={{
                  width: '3rem',
                  height: '3rem',
                  borderRadius: '0.875rem',
                  backgroundColor: 'rgba(239, 68, 68, 0.15)',
                  border: '1px solid rgba(239, 68, 68, 0.35)',
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'center',
                  color: '#f87171',
                  flexShrink: 0
                }}>
                  <AlertTriangle size={24} />
                </div>
                <div style={{ flex: 1 }}>
                  <h3 style={{ margin: 0, fontSize: '1.15rem', fontWeight: 700, color: '#ffffff', lineHeight: '1.4' }}>
                    Delete {deleteTarget.type === 'credential' ? 'Credential' : 'Project'}?
                  </h3>
                  <p style={{ margin: '0.35rem 0 0 0', fontSize: '0.875rem', color: '#94a3b8', lineHeight: '1.5' }}>
                    Are you sure you want to delete <strong style={{ color: '#f8fafc' }}>"{deleteTarget.title}"</strong>? This item will be permanently removed from your vault.
                  </p>
                </div>
                <button
                  onClick={() => setDeleteTarget(null)}
                  style={{
                    padding: '0.35rem',
                    borderRadius: '0.5rem',
                    border: 'none',
                    background: 'transparent',
                    color: '#94a3b8',
                    cursor: 'pointer'
                  }}
                >
                  <X size={18} />
                </button>
              </div>

              <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'flex-end', gap: '0.75rem', marginTop: '1.5rem', paddingTop: '1rem', borderTop: '1px solid rgba(255, 255, 255, 0.08)' }}>
                <button
                  onClick={() => setDeleteTarget(null)}
                  style={{
                    padding: '0.6rem 1.25rem',
                    borderRadius: '0.75rem',
                    border: '1px solid rgba(255, 255, 255, 0.14)',
                    backgroundColor: 'rgba(255, 255, 255, 0.06)',
                    color: '#cbd5e1',
                    fontSize: '0.875rem',
                    fontWeight: 600,
                    cursor: 'pointer',
                    transition: 'all 0.15s ease'
                  }}
                >
                  Cancel
                </button>
                <button
                  onClick={confirmDelete}
                  style={{
                    padding: '0.6rem 1.25rem',
                    borderRadius: '0.75rem',
                    border: 'none',
                    background: 'linear-gradient(135deg, #ef4444 0%, #dc2626 100%)',
                    color: '#ffffff',
                    fontSize: '0.875rem',
                    fontWeight: 600,
                    cursor: 'pointer',
                    boxShadow: '0 4px 12px rgba(239, 68, 68, 0.3)',
                    display: 'flex',
                    alignItems: 'center',
                    gap: '0.4rem'
                  }}
                >
                  <Trash2 size={16} /> Delete
                </button>
              </div>
            </motion.div>
          </div>
        )}
      </AnimatePresence>
    </div>
  );
};
