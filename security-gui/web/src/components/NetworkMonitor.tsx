import React, { useMemo, useState } from 'react';
import { Globe, RefreshCw, Search } from 'lucide-react';
import type { NetworkSnapshot, PrivacyClass } from '../types/security';

interface Props {
  network: NetworkSnapshot | null;
  onRefresh: () => void;
}

export const NetworkMonitor: React.FC<Props> = ({ network, onRefresh }) => {
  const [nefertitiOnly, setNefertitiOnly] = useState(false);
  const [privacyFilter, setPrivacyFilter] = useState<'ALL' | PrivacyClass>('ALL');
  const [query, setQuery] = useState('');

  const filtered = useMemo(() => {
    const list = network?.connections ?? [];
    const q = query.trim().toLowerCase();
    return list.filter((c) => {
      if (nefertitiOnly && !c.is_nefertiti_process) return false;
      if (privacyFilter !== 'ALL' && c.privacy_class !== privacyFilter) return false;
      if (q) {
        const hay = `${c.process_name} ${c.local_addr}:${c.local_port} ${c.remote_addr}:${c.remote_port} ${c.state} ${c.protocol}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  }, [network, nefertitiOnly, privacyFilter, query]);

  const privacyPillStyle = (pc: PrivacyClass) => {
    switch (pc) {
      case 'LOCALHOST':
        return { bg: 'rgba(52,211,153,0.16)', border: 'rgba(52,211,153,0.45)', color: '#6ee7b7' };
      case 'TRUSTED_HIVE':
        return { bg: 'rgba(56,189,248,0.16)', border: 'rgba(56,189,248,0.45)', color: '#38bdf8' };
      default:
        return { bg: 'rgba(251,191,36,0.16)', border: 'rgba(251,191,36,0.45)', color: '#fbbf24' };
    }
  };

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '1rem' }}>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '0.75rem' }}>
        <div>
          <h1 style={{ margin: 0, fontSize: '1.4rem', display: 'flex', alignItems: 'center', gap: '0.5rem' }}>
            <Globe size={21} color="#c0fd12" />
            <span>Network Transparency Monitor</span>
          </h1>
          <p style={{ margin: '0.2rem 0 0', color: '#94a3b8', fontSize: '0.84rem' }}>
            Live OS socket &amp; process inspector (auto-refreshes every 2s in memory — zero disk logging)
          </p>
        </div>
        <button className="btn" onClick={onRefresh}>
          <RefreshCw size={14} />
          <span>Refresh Now</span>
        </button>
      </div>

      {/* Filters */}
      <div className="card" style={{ display: 'flex', alignItems: 'center', gap: '0.65rem', flexWrap: 'wrap' }}>
        <div style={{ position: 'relative', flex: '1 1 220px' }}>
          <Search size={14} color="#94a3b8" style={{ position: 'absolute', left: '0.65rem', top: '50%', transform: 'translateY(-50%)' }} />
          <input
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Filter by process, IP, port, or state..."
            style={{ width: '100%', paddingLeft: '2rem' }}
          />
        </div>

        <button
          className={`btn ${nefertitiOnly ? 'btn-lime' : ''}`}
          onClick={() => setNefertitiOnly((v) => !v)}
        >
          {nefertitiOnly ? '✓ Nefertiti Processes Only' : 'All System Processes'}
        </button>

        {(['ALL', 'LOCALHOST', 'TRUSTED_HIVE', 'EXTERNAL'] as const).map((tag) => (
          <button
            key={tag}
            className={`btn ${privacyFilter === tag ? 'btn-lime' : ''}`}
            onClick={() => setPrivacyFilter(tag)}
          >
            {tag.replace('_', ' ')}
          </button>
        ))}
      </div>

      <div style={{ fontSize: '0.8rem', color: '#94a3b8' }}>
        Showing <strong>{filtered.length}</strong> of {network?.total_connections ?? 0} sockets · Captured{' '}
        {network ? new Date(network.captured_at).toLocaleTimeString() : '—'}
      </div>

      <div className="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Privacy</th>
              <th>Process</th>
              <th>Proto</th>
              <th>Local Endpoint</th>
              <th>Remote Endpoint</th>
              <th>State</th>
            </tr>
          </thead>
          <tbody>
            {filtered.length === 0 ? (
              <tr>
                <td colSpan={6} style={{ textAlign: 'center', color: '#94a3b8', padding: '1.5rem' }}>
                  No matching sockets in current snapshot.
                </td>
              </tr>
            ) : (
              filtered.map((c, idx) => {
                const st = privacyPillStyle(c.privacy_class);
                return (
                  <tr key={`${c.protocol}-${c.local_addr}-${c.local_port}-${c.remote_addr}-${c.remote_port}-${idx}`}>
                    <td>
                      <span
                        className="pill"
                        style={{
                          background: st.bg,
                          border: `1px solid ${st.border}`,
                          color: st.color,
                        }}
                      >
                        {c.privacy_class.replace('_', ' ')}
                      </span>
                    </td>
                    <td>
                      <span style={{ fontWeight: 600 }}>{c.process_name}</span>
                      {c.pid ? <span style={{ color: '#64748b', marginLeft: '0.35rem' }}>#{c.pid}</span> : null}
                      {c.is_nefertiti_process && (
                        <span
                          className="pill"
                          style={{
                            marginLeft: '0.4rem',
                            background: 'rgba(192,253,18,0.12)',
                            border: '1px solid rgba(192,253,18,0.4)',
                            color: '#c0fd12',
                          }}
                        >
                          NEFERTITI
                        </span>
                      )}
                    </td>
                    <td style={{ color: '#94a3b8', textTransform: 'uppercase' }}>{c.protocol}</td>
                    <td style={{ fontFamily: 'ui-monospace, monospace' }}>
                      {c.local_addr}:{c.local_port}
                    </td>
                    <td style={{ fontFamily: 'ui-monospace, monospace' }}>
                      {c.remote_addr}:{c.remote_port}
                    </td>
                    <td style={{ color: c.state === 'ESTABLISHED' ? '#34d399' : '#94a3b8' }}>
                      {c.state}
                    </td>
                  </tr>
                );
              })
            )}
          </tbody>
        </table>
      </div>
    </div>
  );
};
