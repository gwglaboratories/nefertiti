import React, { useState, useEffect, useMemo } from 'react';
import { Link, useNavigate } from 'react-router-dom';
import { motion, AnimatePresence } from 'framer-motion';
import {
  Users,
  Shield,
  ShieldAlert,
  Trash2,
  RefreshCw,
  Search,
  Clock,
  AlertTriangle,
  CheckCircle2,
  ArrowLeft,
  UserCheck,
  UserX,
  Sparkles,
  Flame,
  Calendar,
  Mail,
  Zap,
  X
} from 'lucide-react';
import { AdminService } from '../services/admin.service';
import { sanitizeImageUrl } from '../utils/security';
import { AuthService } from '../services/auth.service';
import type { AdminUser, InactivityLifecycleResult } from '../types/auth.types';

const formatDisplayIdentifier = (val: string | undefined | null, maxLen = 22): string => {
  if (!val) return '';
  const trimmed = val.trim();
  // If it's a guest JWT token like guest_eyJ...
  if (trimmed.startsWith('guest_eyJ') || (trimmed.startsWith('guest_') && trimmed.length > 24)) {
    return `guest_${trimmed.slice(-8)}`;
  }
  // If it's a long JWT token, base64 payload, or long hash
  if (trimmed.startsWith('eyJ') || trimmed.includes('eyJ') || trimmed.length > 28) {
    return `${trimmed.slice(0, 8)}...${trimmed.slice(-6)}`;
  }
  if (trimmed.length <= maxLen) return trimmed;
  return `${trimmed.slice(0, maxLen)}...`;
};

export const AdminUsers: React.FC = () => {
  const navigate = useNavigate();
  const currentUser = AuthService.getUser();

  const [users, setUsers] = useState<AdminUser[]>([]);
  const [loading, setLoading] = useState<boolean>(true);
  const [refreshing, setRefreshing] = useState<boolean>(false);
  const [searchQuery, setSearchQuery] = useState<string>('');
  const [statusFilter, setStatusFilter] = useState<'all' | 'active' | 'warning' | 'critical' | 'admin'>('all');
  const [sortBy, setSortBy] = useState<'idle' | 'created' | 'username'>('idle');
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [successMsg, setSuccessMsg] = useState<string | null>(null);

  // Inactivity Maintenance check state
  const [runningAudit, setRunningAudit] = useState<boolean>(false);
  const [auditResult, setAuditResult] = useState<InactivityLifecycleResult | null>(null);

  // Delete User Modal state
  const [userToDelete, setUserToDelete] = useState<AdminUser | null>(null);
  const [deleteConfirmationText, setDeleteConfirmationText] = useState<string>('');
  const [deleting, setDeleting] = useState<boolean>(false);

  // Reset Idle state
  const [resettingId, setResettingId] = useState<string | null>(null);

  // Role toggle state
  const [updatingRoleId, setUpdatingRoleId] = useState<string | null>(null);

  useEffect(() => {
    if (!currentUser || (!currentUser.is_admin && currentUser.role !== 'admin')) {
      navigate('/dashboard');
      return;
    }
    loadUsers();
  }, []);

  const loadUsers = async () => {
    try {
      setRefreshing(true);
      setErrorMsg(null);
      const userList = await AdminService.listUsers();
      setUsers(userList);
    } catch (err: any) {
      setErrorMsg(err.message || 'Failed to load user list.');
    } finally {
      setLoading(false);
      setRefreshing(false);
    }
  };

  const handleTriggerAudit = async () => {
    try {
      setRunningAudit(true);
      setErrorMsg(null);
      setAuditResult(null);
      const res = await AdminService.triggerInactivityCheck();
      setAuditResult(res);
      setSuccessMsg(
        `Inactivity lifecycle completed: ${res.checked_count} accounts checked, ${res.accounts_deleted} purged for >= 180d inactivity.`
      );
      await loadUsers();
    } catch (err: any) {
      setErrorMsg(err.message || 'Failed to execute inactivity lifecycle audit.');
    } finally {
      setRunningAudit(false);
    }
  };

  const handleResetIdle = async (user: AdminUser) => {
    try {
      setResettingId(user.id);
      setErrorMsg(null);
      await AdminService.resetIdle(user.id);
      setSuccessMsg(`Idle time refreshed to 0 days for @${user.username}.`);
      await loadUsers();
    } catch (err: any) {
      setErrorMsg(err.message || `Failed to reset idle time for @${user.username}.`);
    } finally {
      setResettingId(null);
    }
  };

  const handleToggleRole = async (user: AdminUser) => {
    const newIsAdmin = !user.is_admin;
    const newRole = newIsAdmin ? 'admin' : 'user';
    try {
      setUpdatingRoleId(user.id);
      setErrorMsg(null);
      await AdminService.updateRole(user.id, newRole, newIsAdmin);
      setSuccessMsg(`Updated @${user.username} role to ${newRole.toUpperCase()}.`);
      await loadUsers();
    } catch (err: any) {
      setErrorMsg(err.message || `Failed to update role for @${user.username}.`);
    } finally {
      setUpdatingRoleId(null);
    }
  };

  const handleConfirmDelete = async () => {
    if (!userToDelete) return;
    const txt = deleteConfirmationText.trim();
    const isMatch =
      txt.toLowerCase() === 'delete' ||
      txt === userToDelete.username ||
      (userToDelete.username.length > 16 && (txt === userToDelete.username.slice(0, 10) || txt === formatDisplayIdentifier(userToDelete.username, 16)));

    if (!isMatch) {
      setErrorMsg(`Please type 'DELETE' to confirm deletion.`);
      return;
    }
    try {
      setDeleting(true);
      setErrorMsg(null);
      await AdminService.deleteUser(userToDelete.id);
      setSuccessMsg(`User @${formatDisplayIdentifier(userToDelete.username, 20)} and all associated data permanently deleted.`);
      setUserToDelete(null);
      setDeleteConfirmationText('');
      await loadUsers();
    } catch (err: any) {
      setErrorMsg(err.message || `Failed to delete user @${userToDelete.username}.`);
    } finally {
      setDeleting(false);
    }
  };

  // Metrics calculations
  const metrics = useMemo(() => {
    const total = users.length;
    const active = users.filter((u) => u.idle_days < 90).length;
    const warnings = users.filter((u) => u.idle_days >= 90 && u.idle_days < 175).length;
    const critical = users.filter((u) => u.idle_days >= 175).length;
    const admins = users.filter((u) => u.is_admin || u.role === 'admin').length;
    return { total, active, warnings, critical, admins };
  }, [users]);

  // Filtered and sorted users
  const filteredUsers = useMemo(() => {
    return users
      .filter((user) => {
        // Search filter
        const query = searchQuery.toLowerCase().trim();
        const matchesSearch =
          !query ||
          user.username.toLowerCase().includes(query) ||
          user.email.toLowerCase().includes(query) ||
          (user.full_name && user.full_name.toLowerCase().includes(query));

        if (!matchesSearch) return false;

        // Status filter
        if (statusFilter === 'active') return user.idle_days < 90;
        if (statusFilter === 'warning') return user.idle_days >= 90 && user.idle_days < 175;
        if (statusFilter === 'critical') return user.idle_days >= 175;
        if (statusFilter === 'admin') return user.is_admin || user.role === 'admin';
        return true;
      })
      .sort((a, b) => {
        if (sortBy === 'idle') return b.idle_days - a.idle_days;
        if (sortBy === 'created') return b.created_at - a.created_at;
        return a.username.localeCompare(b.username);
      });
  }, [users, searchQuery, statusFilter, sortBy]);

  const getIdleColor = (idleDays: number) => {
    if (idleDays < 90) return '#c0fd12'; // Cyber Lime
    if (idleDays < 120) return '#facc15'; // Yellow
    if (idleDays < 150) return '#fb923c'; // Orange
    if (idleDays < 170) return '#f97316'; // Deep Orange
    if (idleDays < 175) return '#f43f5e'; // Rose
    return '#ef4444'; // Red
  };

  const getStatusBadge = (user: AdminUser) => {
    if (user.is_admin || user.role === 'admin') {
      return (
        <span className="px-2.5 py-1 rounded-full text-xs font-bold uppercase tracking-wider flex items-center gap-1.5"
          style={{ backgroundColor: 'rgba(192, 253, 18, 0.15)', color: '#c0fd12', border: '1px solid rgba(192, 253, 18, 0.4)' }}>
          <Shield size={12} />
          Admin
        </span>
      );
    }
    if (user.idle_days >= 180) {
      return (
        <span className="px-2.5 py-1 rounded-full text-xs font-bold uppercase tracking-wider flex items-center gap-1.5"
          style={{ backgroundColor: 'rgba(239, 68, 68, 0.2)', color: '#ef4444', border: '1px solid rgba(239, 68, 68, 0.5)' }}>
          <Flame size={12} />
          Expired (Purge Pending)
        </span>
      );
    }
    if (user.idle_days >= 175) {
      return (
        <span className="px-2.5 py-1 rounded-full text-xs font-bold uppercase tracking-wider flex items-center gap-1.5"
          style={{ backgroundColor: 'rgba(239, 68, 68, 0.18)', color: '#f87171', border: '1px solid rgba(239, 68, 68, 0.4)' }}>
          <AlertTriangle size={12} />
          175d Critical ({user.days_until_deletion}d left)
        </span>
      );
    }
    if (user.idle_days >= 170) {
      return (
        <span className="px-2.5 py-1 rounded-full text-xs font-bold uppercase tracking-wider flex items-center gap-1.5"
          style={{ backgroundColor: 'rgba(244, 63, 94, 0.15)', color: '#fb7185', border: '1px solid rgba(244, 63, 94, 0.4)' }}>
          <Clock size={12} />
          170d Urgent ({user.days_until_deletion}d left)
        </span>
      );
    }
    if (user.idle_days >= 150) {
      return (
        <span className="px-2.5 py-1 rounded-full text-xs font-bold uppercase tracking-wider flex items-center gap-1.5"
          style={{ backgroundColor: 'rgba(249, 115, 22, 0.15)', color: '#fb923c', border: '1px solid rgba(249, 115, 22, 0.4)' }}>
          <Clock size={12} />
          150d Warning
        </span>
      );
    }
    if (user.idle_days >= 120) {
      return (
        <span className="px-2.5 py-1 rounded-full text-xs font-bold uppercase tracking-wider flex items-center gap-1.5"
          style={{ backgroundColor: 'rgba(250, 204, 21, 0.15)', color: '#facc15', border: '1px solid rgba(250, 204, 21, 0.4)' }}>
          <Clock size={12} />
          120d Warning
        </span>
      );
    }
    if (user.idle_days >= 90) {
      return (
        <span className="px-2.5 py-1 rounded-full text-xs font-bold uppercase tracking-wider flex items-center gap-1.5"
          style={{ backgroundColor: 'rgba(250, 204, 21, 0.12)', color: '#fef08a', border: '1px solid rgba(250, 204, 21, 0.3)' }}>
          <Clock size={12} />
          90d Warning
        </span>
      );
    }
    return (
      <span className="px-2.5 py-1 rounded-full text-xs font-bold uppercase tracking-wider flex items-center gap-1.5"
        style={{ backgroundColor: 'rgba(192, 253, 18, 0.08)', color: '#c0fd12', border: '1px solid rgba(192, 253, 18, 0.25)' }}>
        <CheckCircle2 size={12} />
        Active ({user.idle_days}d idle)
      </span>
    );
  };

  return (
    <div style={{ minHeight: '100vh', backgroundColor: '#0a0c14', color: '#f8fafc', paddingBottom: '4rem' }}>
      {/* Top Cyber Navigation Bar */}
      <header
        style={{
          borderBottom: '1px solid rgba(192, 253, 18, 0.15)',
          backgroundColor: 'rgba(12, 15, 25, 0.85)',
          backdropFilter: 'blur(16px)',
          position: 'sticky',
          top: 0,
          zIndex: 40,
        }}
      >
        <div style={{ maxWidth: '1400px', margin: '0 auto', padding: '0.85rem 1rem', display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: '0.75rem' }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: '0.75rem', flexWrap: 'wrap', minWidth: 0, maxWidth: '100%' }}>
            <Link
              to="/dashboard"
              style={{
                display: 'flex',
                alignItems: 'center',
                gap: '0.5rem',
                color: '#94a3b8',
                textDecoration: 'none',
                fontSize: '0.85rem',
                fontWeight: 600,
                padding: '0.45rem 0.75rem',
                borderRadius: '0.75rem',
                backgroundColor: 'rgba(255, 255, 255, 0.04)',
                border: '1px solid rgba(255, 255, 255, 0.08)',
                transition: 'all 0.2s ease',
                flexShrink: 0,
              }}
              onMouseEnter={(e) => {
                e.currentTarget.style.color = '#c0fd12';
                e.currentTarget.style.borderColor = 'rgba(192, 253, 18, 0.3)';
              }}
              onMouseLeave={(e) => {
                e.currentTarget.style.color = '#94a3b8';
                e.currentTarget.style.borderColor = 'rgba(255, 255, 255, 0.08)';
              }}
            >
              <ArrowLeft size={16} />
              <span>Dashboard</span>
            </Link>

            <div style={{ display: 'flex', alignItems: 'center', gap: '0.65rem', minWidth: 0, flex: '1 1 auto' }}>
              <div
                style={{
                  width: '2.25rem',
                  height: '2.25rem',
                  borderRadius: '0.75rem',
                  backgroundColor: 'rgba(192, 253, 18, 0.15)',
                  border: '1px solid rgba(192, 253, 18, 0.4)',
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'center',
                  color: '#c0fd12',
                  boxShadow: '0 0 15px rgba(192, 253, 18, 0.25)',
                  flexShrink: 0,
                }}
              >
                <ShieldAlert size={18} />
              </div>
              <div style={{ minWidth: 0 }}>
                <h1 style={{ fontSize: '1.1rem', fontWeight: 800, margin: 0, letterSpacing: '-0.02em', display: 'flex', alignItems: 'center', gap: '0.4rem', flexWrap: 'wrap' }}>
                  <span>Nefertiti Core</span>
                  <span style={{ color: '#c0fd12', fontWeight: 700 }}>Admin Console</span>
                </h1>
                <p style={{ margin: 0, fontSize: '0.72rem', color: '#94a3b8' }}>
                  User Management &amp; Inactivity Lifecycle Enforcement (180-Day Purge Policy)
                </p>
              </div>
            </div>
          </div>

          <div style={{ display: 'flex', alignItems: 'center', gap: '0.5rem', flexWrap: 'wrap', maxWidth: '100%' }}>
            <button
              onClick={handleTriggerAudit}
              disabled={runningAudit}
              style={{
                display: 'flex',
                alignItems: 'center',
                gap: '0.45rem',
                backgroundColor: runningAudit ? 'rgba(192, 253, 18, 0.2)' : 'rgba(192, 253, 18, 0.12)',
                color: '#c0fd12',
                border: '1px solid rgba(192, 253, 18, 0.4)',
                padding: '0.55rem 0.9rem',
                borderRadius: '0.75rem',
                fontSize: '0.8rem',
                fontWeight: 700,
                cursor: runningAudit ? 'not-allowed' : 'pointer',
                transition: 'all 0.2s ease',
                boxShadow: '0 0 15px rgba(192, 253, 18, 0.15)',
              }}
              onMouseEnter={(e) => {
                if (!runningAudit) e.currentTarget.style.backgroundColor = 'rgba(192, 253, 18, 0.25)';
              }}
              onMouseLeave={(e) => {
                if (!runningAudit) e.currentTarget.style.backgroundColor = 'rgba(192, 253, 18, 0.12)';
              }}
            >
              <Zap size={15} className={runningAudit ? 'animate-spin' : ''} />
              <span>{runningAudit ? 'Auditing...' : 'Run Inactivity Audit'}</span>
            </button>

            <button
              onClick={loadUsers}
              disabled={refreshing}
              style={{
                display: 'flex',
                alignItems: 'center',
                gap: '0.45rem',
                backgroundColor: 'rgba(255, 255, 255, 0.05)',
                color: '#f8fafc',
                border: '1px solid rgba(255, 255, 255, 0.1)',
                padding: '0.55rem 0.85rem',
                borderRadius: '0.75rem',
                fontSize: '0.8rem',
                fontWeight: 600,
                cursor: refreshing ? 'not-allowed' : 'pointer',
                transition: 'all 0.2s ease',
              }}
            >
              <RefreshCw size={15} className={refreshing ? 'animate-spin' : ''} />
              <span>Refresh</span>
            </button>
          </div>
        </div>
      </header>

      {/* Main Container */}
      <main style={{ maxWidth: '1400px', margin: '1.5rem auto 0 auto', padding: '0 1rem', overflowX: 'hidden' }}>
        {/* Alerts */}
        <AnimatePresence>
          {errorMsg && (
            <motion.div
              initial={{ opacity: 0, y: -10 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, y: -10 }}
              style={{
                backgroundColor: 'rgba(239, 68, 68, 0.15)',
                border: '1px solid rgba(239, 68, 68, 0.4)',
                borderRadius: '1rem',
                padding: '1rem 1.25rem',
                color: '#fca5a5',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'space-between',
                marginBottom: '1.5rem',
              }}
            >
              <div style={{ display: 'flex', alignItems: 'center', gap: '0.75rem' }}>
                <AlertTriangle size={18} color="#ef4444" />
                <span style={{ fontSize: '0.875rem', fontWeight: 600 }}>{errorMsg}</span>
              </div>
              <button
                onClick={() => setErrorMsg(null)}
                style={{ background: 'transparent', border: 'none', color: '#fca5a5', cursor: 'pointer' }}
              >
                <X size={16} />
              </button>
            </motion.div>
          )}

          {successMsg && (
            <motion.div
              initial={{ opacity: 0, y: -10 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, y: -10 }}
              style={{
                backgroundColor: 'rgba(192, 253, 18, 0.12)',
                border: '1px solid rgba(192, 253, 18, 0.35)',
                borderRadius: '1rem',
                padding: '1rem 1.25rem',
                color: '#c0fd12',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'space-between',
                marginBottom: '1.5rem',
              }}
            >
              <div style={{ display: 'flex', alignItems: 'center', gap: '0.75rem' }}>
                <CheckCircle2 size={18} color="#c0fd12" />
                <span style={{ fontSize: '0.875rem', fontWeight: 600 }}>{successMsg}</span>
              </div>
              <button
                onClick={() => setSuccessMsg(null)}
                style={{ background: 'transparent', border: 'none', color: '#c0fd12', cursor: 'pointer' }}
              >
                <X size={16} />
              </button>
            </motion.div>
          )}

          {auditResult && (
            <motion.div
              initial={{ opacity: 0, scale: 0.98 }}
              animate={{ opacity: 1, scale: 1 }}
              exit={{ opacity: 0 }}
              style={{
                backgroundColor: 'rgba(18, 22, 34, 0.9)',
                border: '1px solid rgba(192, 253, 18, 0.3)',
                borderRadius: '1rem',
                padding: '1.25rem',
                marginBottom: '1.5rem',
                boxShadow: '0 10px 25px rgba(0, 0, 0, 0.5)',
              }}
            >
              <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: '0.75rem' }}>
                <h3 style={{ fontSize: '1rem', fontWeight: 700, margin: 0, color: '#c0fd12', display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
                  <Sparkles size={16} />
                  Inactivity Lifecycle Execution Report
                </h3>
                <button
                  onClick={() => setAuditResult(null)}
                  style={{ background: 'transparent', border: 'none', color: '#94a3b8', cursor: 'pointer' }}
                >
                  <X size={16} />
                </button>
              </div>
              <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(130px, 1fr))', gap: '0.75rem' }}>
                <div style={{ padding: '0.75rem', borderRadius: '0.5rem', backgroundColor: 'rgba(255, 255, 255, 0.04)' }}>
                  <p style={{ margin: 0, fontSize: '0.7rem', color: '#94a3b8', textTransform: 'uppercase' }}>Audited</p>
                  <p style={{ margin: '4px 0 0 0', fontSize: '1.25rem', fontWeight: 800 }}>{auditResult.checked_count}</p>
                </div>
                <div style={{ padding: '0.75rem', borderRadius: '0.5rem', backgroundColor: 'rgba(250, 204, 21, 0.08)' }}>
                  <p style={{ margin: 0, fontSize: '0.7rem', color: '#facc15', textTransform: 'uppercase' }}>90d Warnings</p>
                  <p style={{ margin: '4px 0 0 0', fontSize: '1.25rem', fontWeight: 800, color: '#facc15' }}>{auditResult.warnings_sent_90}</p>
                </div>
                <div style={{ padding: '0.75rem', borderRadius: '0.5rem', backgroundColor: 'rgba(251, 146, 60, 0.08)' }}>
                  <p style={{ margin: 0, fontSize: '0.7rem', color: '#fb923c', textTransform: 'uppercase' }}>120d Warnings</p>
                  <p style={{ margin: '4px 0 0 0', fontSize: '1.25rem', fontWeight: 800, color: '#fb923c' }}>{auditResult.warnings_sent_120}</p>
                </div>
                <div style={{ padding: '0.75rem', borderRadius: '0.5rem', backgroundColor: 'rgba(249, 115, 22, 0.08)' }}>
                  <p style={{ margin: 0, fontSize: '0.7rem', color: '#f97316', textTransform: 'uppercase' }}>150d Warnings</p>
                  <p style={{ margin: '4px 0 0 0', fontSize: '1.25rem', fontWeight: 800, color: '#f97316' }}>{auditResult.warnings_sent_150}</p>
                </div>
                <div style={{ padding: '0.75rem', borderRadius: '0.5rem', backgroundColor: 'rgba(244, 63, 94, 0.08)' }}>
                  <p style={{ margin: 0, fontSize: '0.7rem', color: '#fb7185', textTransform: 'uppercase' }}>170d Urgent</p>
                  <p style={{ margin: '4px 0 0 0', fontSize: '1.25rem', fontWeight: 800, color: '#fb7185' }}>{auditResult.warnings_sent_170}</p>
                </div>
                <div style={{ padding: '0.75rem', borderRadius: '0.5rem', backgroundColor: 'rgba(239, 68, 68, 0.08)' }}>
                  <p style={{ margin: 0, fontSize: '0.7rem', color: '#f87171', textTransform: 'uppercase' }}>175d Critical</p>
                  <p style={{ margin: '4px 0 0 0', fontSize: '1.25rem', fontWeight: 800, color: '#f87171' }}>{auditResult.warnings_sent_175}</p>
                </div>
                <div style={{ padding: '0.75rem', borderRadius: '0.5rem', backgroundColor: 'rgba(239, 68, 68, 0.15)' }}>
                  <p style={{ margin: 0, fontSize: '0.7rem', color: '#ef4444', textTransform: 'uppercase' }}>Purged (&gt;=180d)</p>
                  <p style={{ margin: '4px 0 0 0', fontSize: '1.25rem', fontWeight: 800, color: '#ef4444' }}>{auditResult.accounts_deleted}</p>
                </div>
              </div>
            </motion.div>
          )}
        </AnimatePresence>

        {/* Inactivity Policy Overview Banner */}
        <section
          style={{
            backgroundColor: 'rgba(16, 20, 31, 0.7)',
            borderRadius: '1.25rem',
            border: '1px solid rgba(192, 253, 18, 0.2)',
            padding: '1.25rem 1.5rem',
            marginBottom: '2rem',
            backdropFilter: 'blur(10px)',
          }}
        >
          <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: '1rem', marginBottom: '1rem' }}>
            <div>
              <span style={{ fontSize: '0.75rem', textTransform: 'uppercase', color: '#c0fd12', fontWeight: 700, letterSpacing: '0.05em' }}>
                Account Lifecycle Policy
              </span>
              <h2 style={{ fontSize: '1.15rem', fontWeight: 700, margin: '2px 0 0 0' }}>
                180-Day Automated Inactivity Purge &amp; Warning Progression
              </h2>
            </div>
            <div style={{ fontSize: '0.8rem', color: '#94a3b8' }}>
              Logging in before 180 days instantly refreshes idle timer back to 0 days.
            </div>
          </div>

          {/* Stepper Visualization */}
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(180px, 1fr))', gap: '0.75rem' }}>
            <div style={{ padding: '0.85rem', borderRadius: '0.75rem', backgroundColor: 'rgba(250, 204, 21, 0.08)', border: '1px solid rgba(250, 204, 21, 0.25)' }}>
              <span style={{ fontSize: '0.7rem', color: '#facc15', fontWeight: 700 }}>STAGE 1 • 90 DAYS</span>
              <p style={{ margin: '4px 0 0 0', fontSize: '0.85rem', fontWeight: 600 }}>First Friendly Reminder</p>
              <p style={{ margin: '2px 0 0 0', fontSize: '0.75rem', color: '#94a3b8' }}>Sent once user hits 90d idle</p>
            </div>
            <div style={{ padding: '0.85rem', borderRadius: '0.75rem', backgroundColor: 'rgba(251, 146, 60, 0.08)', border: '1px solid rgba(251, 146, 60, 0.25)' }}>
              <span style={{ fontSize: '0.7rem', color: '#fb923c', fontWeight: 700 }}>STAGE 2 • 120 DAYS</span>
              <p style={{ margin: '4px 0 0 0', fontSize: '0.85rem', fontWeight: 600 }}>Second Inactivity Notice</p>
              <p style={{ margin: '2px 0 0 0', fontSize: '0.75rem', color: '#94a3b8' }}>60 days remaining before purge</p>
            </div>
            <div style={{ padding: '0.85rem', borderRadius: '0.75rem', backgroundColor: 'rgba(249, 115, 22, 0.08)', border: '1px solid rgba(249, 115, 22, 0.25)' }}>
              <span style={{ fontSize: '0.7rem', color: '#f97316', fontWeight: 700 }}>STAGE 3 • 150 DAYS</span>
              <p style={{ margin: '4px 0 0 0', fontSize: '0.85rem', fontWeight: 600 }}>Final Month Escalation</p>
              <p style={{ margin: '2px 0 0 0', fontSize: '0.75rem', color: '#94a3b8' }}>30 days remaining</p>
            </div>
            <div style={{ padding: '0.85rem', borderRadius: '0.75rem', backgroundColor: 'rgba(244, 63, 94, 0.08)', border: '1px solid rgba(244, 63, 94, 0.25)' }}>
              <span style={{ fontSize: '0.7rem', color: '#fb7185', fontWeight: 700 }}>STAGE 4 • 170 DAYS</span>
              <p style={{ margin: '4px 0 0 0', fontSize: '0.85rem', fontWeight: 600 }}>10-Day Urgent Countdown</p>
              <p style={{ margin: '2px 0 0 0', fontSize: '0.75rem', color: '#94a3b8' }}>Action urgently requested</p>
            </div>
            <div style={{ padding: '0.85rem', borderRadius: '0.75rem', backgroundColor: 'rgba(239, 68, 68, 0.1)', border: '1px solid rgba(239, 68, 68, 0.35)' }}>
              <span style={{ fontSize: '0.7rem', color: '#f87171', fontWeight: 700 }}>STAGE 5 • 175 DAYS</span>
              <p style={{ margin: '4px 0 0 0', fontSize: '0.85rem', fontWeight: 600 }}>5-Day Critical Warning</p>
              <p style={{ margin: '2px 0 0 0', fontSize: '0.75rem', color: '#94a3b8' }}>Last warning before purge</p>
            </div>
            <div style={{ padding: '0.85rem', borderRadius: '0.75rem', backgroundColor: 'rgba(239, 68, 68, 0.18)', border: '1px solid rgba(239, 68, 68, 0.5)' }}>
              <span style={{ fontSize: '0.7rem', color: '#ef4444', fontWeight: 800 }}>STAGE 6 • 180 DAYS</span>
              <p style={{ margin: '4px 0 0 0', fontSize: '0.85rem', fontWeight: 700 }}>Permanent Purge</p>
              <p style={{ margin: '2px 0 0 0', fontSize: '0.75rem', color: '#fca5a5' }}>Credentials, billing, and row purged</p>
            </div>
          </div>
        </section>

        {/* Metrics Cards */}
        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(200px, 1fr))', gap: '1rem', marginBottom: '2rem' }}>
          <div
            onClick={() => setStatusFilter('all')}
            style={{
              backgroundColor: statusFilter === 'all' ? 'rgba(192, 253, 18, 0.08)' : 'rgba(16, 20, 31, 0.6)',
              border: statusFilter === 'all' ? '1px solid rgba(192, 253, 18, 0.5)' : '1px solid rgba(255, 255, 255, 0.08)',
              borderRadius: '1rem',
              padding: '1.25rem',
              cursor: 'pointer',
              transition: 'all 0.2s ease',
            }}
          >
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', color: '#94a3b8' }}>
              <span style={{ fontSize: '0.75rem', fontWeight: 700, textTransform: 'uppercase' }}>Total Users</span>
              <Users size={18} />
            </div>
            <p style={{ margin: '0.5rem 0 0 0', fontSize: '1.75rem', fontWeight: 800 }}>{metrics.total}</p>
          </div>

          <div
            onClick={() => setStatusFilter('active')}
            style={{
              backgroundColor: statusFilter === 'active' ? 'rgba(192, 253, 18, 0.12)' : 'rgba(16, 20, 31, 0.6)',
              border: statusFilter === 'active' ? '1px solid rgba(192, 253, 18, 0.5)' : '1px solid rgba(255, 255, 255, 0.08)',
              borderRadius: '1rem',
              padding: '1.25rem',
              cursor: 'pointer',
              transition: 'all 0.2s ease',
            }}
          >
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', color: '#c0fd12' }}>
              <span style={{ fontSize: '0.75rem', fontWeight: 700, textTransform: 'uppercase' }}>Active (&lt;90d)</span>
              <UserCheck size={18} />
            </div>
            <p style={{ margin: '0.5rem 0 0 0', fontSize: '1.75rem', fontWeight: 800, color: '#c0fd12' }}>{metrics.active}</p>
          </div>

          <div
            onClick={() => setStatusFilter('warning')}
            style={{
              backgroundColor: statusFilter === 'warning' ? 'rgba(250, 204, 21, 0.12)' : 'rgba(16, 20, 31, 0.6)',
              border: statusFilter === 'warning' ? '1px solid rgba(250, 204, 21, 0.5)' : '1px solid rgba(255, 255, 255, 0.08)',
              borderRadius: '1rem',
              padding: '1.25rem',
              cursor: 'pointer',
              transition: 'all 0.2s ease',
            }}
          >
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', color: '#facc15' }}>
              <span style={{ fontSize: '0.75rem', fontWeight: 700, textTransform: 'uppercase' }}>Warnings (90-174d)</span>
              <Clock size={18} />
            </div>
            <p style={{ margin: '0.5rem 0 0 0', fontSize: '1.75rem', fontWeight: 800, color: '#facc15' }}>{metrics.warnings}</p>
          </div>

          <div
            onClick={() => setStatusFilter('critical')}
            style={{
              backgroundColor: statusFilter === 'critical' ? 'rgba(239, 68, 68, 0.15)' : 'rgba(16, 20, 31, 0.6)',
              border: statusFilter === 'critical' ? '1px solid rgba(239, 68, 68, 0.5)' : '1px solid rgba(255, 255, 255, 0.08)',
              borderRadius: '1rem',
              padding: '1.25rem',
              cursor: 'pointer',
              transition: 'all 0.2s ease',
            }}
          >
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', color: '#ef4444' }}>
              <span style={{ fontSize: '0.75rem', fontWeight: 700, textTransform: 'uppercase' }}>Critical (&gt;=175d)</span>
              <Flame size={18} />
            </div>
            <p style={{ margin: '0.5rem 0 0 0', fontSize: '1.75rem', fontWeight: 800, color: '#ef4444' }}>{metrics.critical}</p>
          </div>

          <div
            onClick={() => setStatusFilter('admin')}
            style={{
              backgroundColor: statusFilter === 'admin' ? 'rgba(192, 253, 18, 0.15)' : 'rgba(16, 20, 31, 0.6)',
              border: statusFilter === 'admin' ? '1px solid rgba(192, 253, 18, 0.5)' : '1px solid rgba(255, 255, 255, 0.08)',
              borderRadius: '1rem',
              padding: '1.25rem',
              cursor: 'pointer',
              transition: 'all 0.2s ease',
            }}
          >
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', color: '#c0fd12' }}>
              <span style={{ fontSize: '0.75rem', fontWeight: 700, textTransform: 'uppercase' }}>Admins</span>
              <Shield size={18} />
            </div>
            <p style={{ margin: '0.5rem 0 0 0', fontSize: '1.75rem', fontWeight: 800 }}>{metrics.admins}</p>
          </div>
        </div>

        {/* Filter and Search Bar */}
        <div
          style={{
            backgroundColor: 'rgba(16, 20, 31, 0.8)',
            border: '1px solid rgba(255, 255, 255, 0.08)',
            borderRadius: '1.25rem',
            padding: '1rem 1.25rem',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            flexWrap: 'wrap',
            gap: '1rem',
            marginBottom: '1.5rem',
          }}
        >
          {/* Search Input */}
          <div style={{ position: 'relative', flex: '1', minWidth: 'min(260px, 100%)', maxWidth: '100%' }}>
            <Search size={18} style={{ position: 'absolute', left: '1rem', top: '50%', transform: 'translateY(-50%)', color: '#94a3b8' }} />
            <input
              type="text"
              placeholder="Search by username, full name, or email..."
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              style={{
                width: '100%',
                padding: '0.65rem 1rem 0.65rem 2.75rem',
                backgroundColor: 'rgba(10, 12, 20, 0.7)',
                border: '1px solid rgba(255, 255, 255, 0.1)',
                borderRadius: '0.75rem',
                color: '#f8fafc',
                fontSize: '0.875rem',
                outline: 'none',
              }}
              onFocus={(e) => (e.target.style.borderColor = 'rgba(192, 253, 18, 0.5)')}
              onBlur={(e) => (e.target.style.borderColor = 'rgba(255, 255, 255, 0.1)')}
            />
          </div>

          {/* Filter Pills */}
          <div style={{ display: 'flex', alignItems: 'center', gap: '0.5rem', flexWrap: 'wrap' }}>
            <span style={{ fontSize: '0.75rem', color: '#94a3b8', fontWeight: 600 }}>Filter:</span>
            {(['all', 'active', 'warning', 'critical', 'admin'] as const).map((filter) => (
              <button
                key={filter}
                onClick={() => setStatusFilter(filter)}
                style={{
                  padding: '0.45rem 0.85rem',
                  borderRadius: '0.5rem',
                  fontSize: '0.75rem',
                  fontWeight: 700,
                  textTransform: 'uppercase',
                  border: statusFilter === filter ? '1px solid #c0fd12' : '1px solid rgba(255, 255, 255, 0.08)',
                  backgroundColor: statusFilter === filter ? 'rgba(192, 253, 18, 0.15)' : 'rgba(255, 255, 255, 0.03)',
                  color: statusFilter === filter ? '#c0fd12' : '#94a3b8',
                  cursor: 'pointer',
                  transition: 'all 0.15s ease',
                }}
              >
                {filter}
              </button>
            ))}
          </div>

          {/* Sort selector */}
          <div style={{ display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
            <span style={{ fontSize: '0.75rem', color: '#94a3b8', fontWeight: 600 }}>Sort:</span>
            <select
              value={sortBy}
              onChange={(e) => setSortBy(e.target.value as any)}
              style={{
                backgroundColor: 'rgba(10, 12, 20, 0.8)',
                color: '#f8fafc',
                border: '1px solid rgba(255, 255, 255, 0.1)',
                borderRadius: '0.5rem',
                padding: '0.45rem 0.75rem',
                fontSize: '0.75rem',
                fontWeight: 600,
                outline: 'none',
                cursor: 'pointer',
              }}
            >
              <option value="idle">Most Inactive (Idle Days)</option>
              <option value="created">Recently Joined</option>
              <option value="username">Username A-Z</option>
            </select>
          </div>
        </div>

        {/* User List Table / Cards */}
        {loading ? (
          <div style={{ textAlign: 'center', padding: '4rem 0', color: '#94a3b8' }}>
            <RefreshCw size={28} className="animate-spin" style={{ margin: '0 auto 1rem auto', color: '#c0fd12' }} />
            <p style={{ margin: 0, fontSize: '0.9rem' }}>Loading user registry &amp; activity telemetry...</p>
          </div>
        ) : filteredUsers.length === 0 ? (
          <div
            style={{
              textAlign: 'center',
              padding: '4rem 1.5rem',
              backgroundColor: 'rgba(16, 20, 31, 0.5)',
              borderRadius: '1.25rem',
              border: '1px dashed rgba(255, 255, 255, 0.1)',
            }}
          >
            <UserX size={36} style={{ margin: '0 auto 0.75rem auto', color: '#94a3b8' }} />
            <h3 style={{ fontSize: '1.1rem', fontWeight: 700, margin: '0 0 0.25rem 0' }}>No users found</h3>
            <p style={{ color: '#94a3b8', fontSize: '0.875rem', margin: 0 }}>
              Try adjusting your search criteria or status filter.
            </p>
          </div>
        ) : (
          <div style={{ display: 'flex', flexDirection: 'column', gap: '1rem' }}>
            {filteredUsers.map((user) => {
              const idleColor = getIdleColor(user.idle_days);
              const idlePercent = Math.min(100, Math.round((user.idle_days / 180) * 100));
              const isCurrentUser = currentUser?.id === user.id;

              return (
                <motion.div
                  key={user.id}
                  layout
                  initial={{ opacity: 0, y: 10 }}
                  animate={{ opacity: 1, y: 0 }}
                  style={{
                    backgroundColor: 'rgba(16, 20, 31, 0.85)',
                    borderRadius: '1.25rem',
                    border: '1px solid rgba(255, 255, 255, 0.08)',
                    padding: '1.25rem 1.5rem',
                    display: 'flex',
                    flexDirection: 'column',
                    gap: '1rem',
                    transition: 'border-color 0.2s ease',
                  }}
                  onMouseEnter={(e) => (e.currentTarget.style.borderColor = 'rgba(192, 253, 18, 0.25)')}
                  onMouseLeave={(e) => (e.currentTarget.style.borderColor = 'rgba(255, 255, 255, 0.08)')}
                >
                  <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: '1rem' }}>
                    {/* User Identity */}
                    <div style={{ display: 'flex', alignItems: 'center', gap: '1rem', minWidth: 0, flex: '1 1 320px', maxWidth: '100%' }}>
                      <div
                        style={{
                          width: '3.25rem',
                          height: '3.25rem',
                          borderRadius: '1rem',
                          backgroundColor: 'rgba(192, 253, 18, 0.1)',
                          border: '1px solid rgba(192, 253, 18, 0.3)',
                          display: 'flex',
                          alignItems: 'center',
                          justifyContent: 'center',
                          color: '#c0fd12',
                          fontWeight: 800,
                          fontSize: '1.15rem',
                          overflow: 'hidden',
                          flexShrink: 0,
                        }}
                      >
                        {sanitizeImageUrl(user.avatar_url) ? (
                          <img src={sanitizeImageUrl(user.avatar_url)!} alt={user.username} style={{ width: '100%', height: '100%', objectFit: 'cover' }} />
                        ) : (
                          (user.full_name || user.username).startsWith('guest_') ? 'GU' : user.username.slice(0, 2).toUpperCase()
                        )}
                      </div>

                      <div style={{ minWidth: 0, flex: 1, overflow: 'hidden' }}>
                        <div style={{ display: 'flex', alignItems: 'center', gap: '0.65rem', flexWrap: 'wrap', minWidth: 0 }}>
                          <span
                            title={user.full_name || user.username}
                            style={{
                              fontSize: '1.05rem',
                              fontWeight: 800,
                              maxWidth: '240px',
                              overflow: 'hidden',
                              textOverflow: 'ellipsis',
                              whiteSpace: 'nowrap',
                              display: 'inline-block',
                            }}
                          >
                            {formatDisplayIdentifier(user.full_name || user.username, 24)}
                          </span>
                          <span
                            title={`@${user.username}`}
                            style={{
                              fontSize: '0.85rem',
                              color: '#94a3b8',
                              maxWidth: '180px',
                              overflow: 'hidden',
                              textOverflow: 'ellipsis',
                              whiteSpace: 'nowrap',
                              display: 'inline-block',
                            }}
                          >
                            @{formatDisplayIdentifier(user.username, 16)}
                          </span>
                          {isCurrentUser && (
                            <span style={{ fontSize: '0.7rem', padding: '0.15rem 0.5rem', borderRadius: '0.35rem', backgroundColor: 'rgba(192, 253, 18, 0.15)', color: '#c0fd12', fontWeight: 700, flexShrink: 0 }}>
                              YOU
                            </span>
                          )}
                          <div style={{ flexShrink: 0 }}>
                            {getStatusBadge(user)}
                          </div>
                        </div>
                        <div style={{ display: 'flex', alignItems: 'center', gap: '0.85rem', marginTop: '0.35rem', fontSize: '0.8rem', color: '#94a3b8', flexWrap: 'wrap', minWidth: 0 }}>
                          <span
                            title={user.email}
                            style={{
                              display: 'flex',
                              alignItems: 'center',
                              gap: '0.35rem',
                              maxWidth: '240px',
                              overflow: 'hidden',
                              textOverflow: 'ellipsis',
                              whiteSpace: 'nowrap',
                            }}
                          >
                            <Mail size={13} style={{ flexShrink: 0 }} />
                            <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                              {user.email}
                            </span>
                          </span>
                          <span>•</span>
                          <span style={{ display: 'flex', alignItems: 'center', gap: '0.35rem', flexShrink: 0 }}>
                            <Calendar size={13} />
                            Joined {new Date(user.created_at * 1000).toLocaleDateString()}
                          </span>
                          <span>•</span>
                          <span style={{ display: 'flex', alignItems: 'center', gap: '0.35rem', flexShrink: 0 }}>
                            <Clock size={13} />
                            Last Active {user.idle_days === 0 ? 'Today' : `${user.idle_days} days ago`}
                          </span>
                        </div>
                      </div>
                    </div>

                    {/* Actions Menu */}
                    <div style={{ display: 'flex', alignItems: 'center', gap: '0.5rem', flexWrap: 'wrap' }}>
                      <button
                        onClick={() => handleResetIdle(user)}
                        disabled={resettingId === user.id}
                        title="Refreshes idle time back to 0 days (as if user logged in)"
                        style={{
                          display: 'flex',
                          alignItems: 'center',
                          gap: '0.4rem',
                          backgroundColor: 'rgba(192, 253, 18, 0.08)',
                          color: '#c0fd12',
                          border: '1px solid rgba(192, 253, 18, 0.3)',
                          padding: '0.45rem 0.85rem',
                          borderRadius: '0.65rem',
                          fontSize: '0.75rem',
                          fontWeight: 700,
                          cursor: resettingId === user.id ? 'not-allowed' : 'pointer',
                          transition: 'all 0.15s ease',
                        }}
                      >
                        <RefreshCw size={13} className={resettingId === user.id ? 'animate-spin' : ''} />
                        <span>Reset Idle</span>
                      </button>

                      <button
                        onClick={() => handleToggleRole(user)}
                        disabled={updatingRoleId === user.id || isCurrentUser}
                        title={user.is_admin ? 'Demote to regular user' : 'Promote to administrator'}
                        style={{
                          display: 'flex',
                          alignItems: 'center',
                          gap: '0.4rem',
                          backgroundColor: user.is_admin ? 'rgba(255, 255, 255, 0.05)' : 'rgba(192, 253, 18, 0.12)',
                          color: user.is_admin ? '#cbd5e1' : '#c0fd12',
                          border: '1px solid rgba(255, 255, 255, 0.15)',
                          padding: '0.45rem 0.85rem',
                          borderRadius: '0.65rem',
                          fontSize: '0.75rem',
                          fontWeight: 700,
                          cursor: updatingRoleId === user.id || isCurrentUser ? 'not-allowed' : 'pointer',
                          opacity: isCurrentUser ? 0.6 : 1,
                        }}
                      >
                        <Shield size={13} />
                        <span>{user.is_admin ? 'Demote Admin' : 'Make Admin'}</span>
                      </button>

                      <button
                        onClick={() => {
                          setUserToDelete(user);
                          setDeleteConfirmationText('');
                        }}
                        disabled={isCurrentUser}
                        title={isCurrentUser ? 'Cannot delete your own active admin session' : 'Permanently delete user account and all vault data'}
                        style={{
                          display: 'flex',
                          alignItems: 'center',
                          gap: '0.4rem',
                          backgroundColor: 'rgba(239, 68, 68, 0.1)',
                          color: '#f87171',
                          border: '1px solid rgba(239, 68, 68, 0.3)',
                          padding: '0.45rem 0.85rem',
                          borderRadius: '0.65rem',
                          fontSize: '0.75rem',
                          fontWeight: 700,
                          cursor: isCurrentUser ? 'not-allowed' : 'pointer',
                          opacity: isCurrentUser ? 0.5 : 1,
                          transition: 'all 0.15s ease',
                        }}
                        onMouseEnter={(e) => {
                          if (!isCurrentUser) e.currentTarget.style.backgroundColor = 'rgba(239, 68, 68, 0.2)';
                        }}
                        onMouseLeave={(e) => {
                          if (!isCurrentUser) e.currentTarget.style.backgroundColor = 'rgba(239, 68, 68, 0.1)';
                        }}
                      >
                        <Trash2 size={13} />
                        <span>Delete Account</span>
                      </button>
                    </div>
                  </div>

                  {/* Idle Days Progress Meter */}
                  <div
                    style={{
                      backgroundColor: 'rgba(10, 12, 20, 0.6)',
                      borderRadius: '0.75rem',
                      padding: '0.75rem 1rem',
                      border: '1px solid rgba(255, 255, 255, 0.05)',
                    }}
                  >
                    <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: '0.4rem', fontSize: '0.75rem' }}>
                      <span style={{ color: '#94a3b8', display: 'flex', alignItems: 'center', gap: '0.4rem' }}>
                        <Clock size={13} />
                        <strong>Inactivity Duration:</strong> {user.idle_days} days inactive
                      </span>
                      <span style={{ color: idleColor, fontWeight: 700 }}>
                        {user.is_admin ? (
                          'Exempt from automated deletion (Admin)'
                        ) : user.days_until_deletion <= 0 ? (
                          'Pending deletion (180+ days)'
                        ) : (
                          `${user.days_until_deletion} days until automated deletion (180d)`
                        )}
                      </span>
                    </div>

                    {/* Visual Meter Bar */}
                    <div
                      style={{
                        height: '6px',
                        width: '100%',
                        backgroundColor: 'rgba(255, 255, 255, 0.08)',
                        borderRadius: '3px',
                        overflow: 'hidden',
                        position: 'relative',
                      }}
                    >
                      <div
                        style={{
                          height: '100%',
                          width: `${idlePercent}%`,
                          backgroundColor: idleColor,
                          borderRadius: '3px',
                          boxShadow: `0 0 10px ${idleColor}`,
                          transition: 'width 0.4s ease',
                        }}
                      />
                    </div>

                    <div style={{ display: 'flex', justifyContent: 'space-between', marginTop: '0.35rem', fontSize: '0.65rem', color: '#64748b' }}>
                      <span>0d (Active)</span>
                      <span>90d (Warn 1)</span>
                      <span>120d (Warn 2)</span>
                      <span>150d (Warn 3)</span>
                      <span>170d (Urgent)</span>
                      <span>175d (Critical)</span>
                      <span style={{ color: '#ef4444', fontWeight: 700 }}>180d (Purge)</span>
                    </div>
                  </div>
                </motion.div>
              );
            })}
          </div>
        )}
      </main>

      {/* Delete Account Confirmation Modal */}
      <AnimatePresence>
        {userToDelete && (
          <div
            style={{
              position: 'fixed',
              inset: 0,
              backgroundColor: 'rgba(0, 0, 0, 0.85)',
              backdropFilter: 'blur(10px)',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              zIndex: 100,
              padding: '1rem',
            }}
          >
            <motion.div
              initial={{ opacity: 0, scale: 0.95, y: 15 }}
              animate={{ opacity: 1, scale: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.95, y: 15 }}
              style={{
                backgroundColor: '#101422',
                border: '1px solid rgba(239, 68, 68, 0.4)',
                borderRadius: '1.5rem',
                padding: '2rem',
                maxWidth: '520px',
                width: '100%',
                boxShadow: '0 25px 50px rgba(0, 0, 0, 0.9), 0 0 35px rgba(239, 68, 68, 0.15)',
              }}
            >
              <div style={{ display: 'flex', alignItems: 'center', gap: '1rem', marginBottom: '1.25rem' }}>
                <div
                  style={{
                    width: '3.5rem',
                    height: '3.5rem',
                    borderRadius: '1rem',
                    backgroundColor: 'rgba(239, 68, 68, 0.15)',
                    border: '1px solid rgba(239, 68, 68, 0.5)',
                    display: 'flex',
                    alignItems: 'center',
                    justifyContent: 'center',
                    color: '#ef4444',
                  }}
                >
                  <Trash2 size={24} />
                </div>
                <div>
                  <h3 style={{ fontSize: '1.25rem', fontWeight: 800, margin: 0, color: '#f8fafc' }}>
                    Confirm Account Deletion
                  </h3>
                  <p style={{ margin: '2px 0 0 0', fontSize: '0.85rem', color: '#94a3b8' }}>
                    This action is permanent and cannot be reversed.
                  </p>
                </div>
              </div>

              <div
                style={{
                  backgroundColor: 'rgba(239, 68, 68, 0.08)',
                  border: '1px solid rgba(239, 68, 68, 0.25)',
                  borderRadius: '1rem',
                  padding: '1rem',
                  fontSize: '0.875rem',
                  color: '#fca5a5',
                  marginBottom: '1.5rem',
                  lineHeight: 1.5,
                  wordBreak: 'break-word',
                }}
              >
                You are about to permanently purge account <strong style={{ color: '#fff' }}>@{formatDisplayIdentifier(userToDelete.username, 24)}</strong> ({userToDelete.email}).
                All associated encrypted vault credentials, chat histories, billing balances, and session projects will be permanently eradicated.
              </div>

              <div style={{ marginBottom: '1.5rem' }}>
                <label style={{ display: 'block', fontSize: '0.8rem', color: '#94a3b8', marginBottom: '0.5rem', fontWeight: 600 }}>
                  To confirm, type <span style={{ color: '#ef4444', fontWeight: 700 }}>DELETE</span>:
                </label>
                <input
                  type="text"
                  placeholder="Type DELETE to confirm"
                  value={deleteConfirmationText}
                  onChange={(e) => setDeleteConfirmationText(e.target.value)}
                  style={{
                    width: '100%',
                    padding: '0.75rem 1rem',
                    backgroundColor: 'rgba(0, 0, 0, 0.5)',
                    border: '1px solid rgba(255, 255, 255, 0.15)',
                    borderRadius: '0.75rem',
                    color: '#f8fafc',
                    fontSize: '0.9rem',
                    outline: 'none',
                  }}
                  onFocus={(e) => (e.target.style.borderColor = 'rgba(239, 68, 68, 0.6)')}
                  onBlur={(e) => (e.target.style.borderColor = 'rgba(255, 255, 255, 0.15)')}
                />
              </div>

              <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'flex-end', gap: '0.75rem' }}>
                <button
                  onClick={() => {
                    setUserToDelete(null);
                    setDeleteConfirmationText('');
                  }}
                  style={{
                    padding: '0.65rem 1.25rem',
                    borderRadius: '0.75rem',
                    backgroundColor: 'rgba(255, 255, 255, 0.05)',
                    border: '1px solid rgba(255, 255, 255, 0.1)',
                    color: '#cbd5e1',
                    fontSize: '0.875rem',
                    fontWeight: 600,
                    cursor: 'pointer',
                  }}
                >
                  Cancel
                </button>
                <button
                  onClick={handleConfirmDelete}
                  disabled={
                    deleting ||
                    (deleteConfirmationText.trim().toLowerCase() !== 'delete' &&
                      deleteConfirmationText.trim() !== userToDelete.username)
                  }
                  style={{
                    padding: '0.65rem 1.5rem',
                    borderRadius: '0.75rem',
                    backgroundColor: '#ef4444',
                    border: 'none',
                    color: '#ffffff',
                    fontSize: '0.875rem',
                    fontWeight: 700,
                    cursor:
                      deleting ||
                      (deleteConfirmationText.trim().toLowerCase() !== 'delete' &&
                        deleteConfirmationText.trim() !== userToDelete.username)
                        ? 'not-allowed'
                        : 'pointer',
                    opacity:
                      deleteConfirmationText.trim().toLowerCase() !== 'delete' &&
                      deleteConfirmationText.trim() !== userToDelete.username
                        ? 0.5
                        : 1,
                    boxShadow: '0 0 20px rgba(239, 68, 68, 0.35)',
                  }}
                >
                  {deleting ? 'Purging Account...' : 'Permanently Delete User'}
                </button>
              </div>
            </motion.div>
          </div>
        )}
      </AnimatePresence>
    </div>
  );
};
