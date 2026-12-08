import React, { useEffect, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { motion } from 'framer-motion';
import { CreditCard, CheckCircle2, Crown, Zap, ArrowLeft, Cpu, ExternalLink, Loader2, AlertCircle, TrendingUp, History } from 'lucide-react';
import { BillingService } from '../services/billing.service';
import { AuthService } from '../services/auth.service';
import type { BillingBalance, BillingTransaction } from '../types/auth.types';

export const Billing: React.FC = () => {
  const navigate = useNavigate();
  const [balance, setBalance] = useState<BillingBalance | null>(null);
  const [history, setHistory] = useState<BillingTransaction[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');

  useEffect(() => {
    const currentUser = AuthService.getUser();
    if (!currentUser) {
      navigate('/login');
      return;
    }
    fetchData();
  }, [navigate]);

  const fetchData = async () => {
    setLoading(true);
    try {
      const [bal, hist] = await Promise.all([
        BillingService.getBalance(),
        BillingService.getHistory()
      ]);
      setBalance(bal);
      setHistory(hist);
    } catch (err) {
      setError('Failed to load billing data');
    } finally {
      setLoading(false);
    }
  };

  // Self-service top-up is intentionally disabled until verified payment processing is integrated.

  const plans = [
    {
      name: 'Explorer',
      price: 'Free',
      description: 'Perfect for individual hive exploration.',
      features: ['Basic Agent Communication', '2 Active Agents', 'Community Support', 'Standard Identity Protection'],
      current: true,
    },
    {
      name: 'Architect',
      price: '$29',
      period: '/mo',
      description: 'For builders creating complex AI systems.',
      features: ['Priority Billing Features', 'Unlimited Agents', 'Direct Support', 'Advanced Identity Shielding', 'Custom AI workflows'],
      current: false,
      popular: true,
    },
    {
      name: 'Sovereign',
      price: '$99',
      period: '/mo',
      description: 'Enterprise grade hive control and security.',
      features: ['Dedicated Billing Features', 'White-label Agents', '24/7 Priority Support', 'Military-grade Identity Vault', 'Full API access'],
      current: false,
    }
  ];

  if (loading) {
    return (
      <div className="min-h-screen flex items-center justify-center bg-[#fdfdfd]">
        <div className="text-center space-y-4">
          <Loader2 className="w-12 h-12 text-gold animate-spin mx-auto" />
          <p className="text-slate-500 font-medium font-serif italic">Accessing the Royal Treasury...</p>
        </div>
      </div>
    );
  }

  if (error) {
    return (
      <div className="min-h-screen flex items-center justify-center bg-[#fdfdfd]">
        <div className="glass p-8 rounded-3xl text-center space-y-4 max-w-sm border-red-100">
          <AlertCircle className="w-12 h-12 text-red-500 mx-auto" />
          <h3 className="text-xl font-serif font-bold text-slate-800">Connection Failed</h3>
          <p className="text-slate-500 text-sm">{error}</p>
          <button 
            onClick={() => fetchData()}
            className="w-full py-3 bg-gold-dark text-white rounded-xl font-medium"
          >
            Retry Connection
          </button>
        </div>
      </div>
    );
  }

  return (
    <div className="min-h-screen bg-[#fdfdfd] py-12 px-4 md:px-8">
      <div className="max-w-6xl mx-auto space-y-12">
        
        {/* Header */}
        <div className="flex flex-col md:flex-row md:items-center justify-between gap-6">
          <div className="space-y-2">
            <button 
              onClick={() => navigate('/dashboard')}
              className="flex items-center gap-2 text-slate-500 hover:text-gold-dark transition-colors mb-4"
              style={{ background: 'none', border: 'none', cursor: 'pointer' }}
            >
              <ArrowLeft size={18} />
              <span className="font-medium">Back to My Hive</span>
            </button>
            <div className="flex items-center gap-3">
              <CreditCard size={32} className="text-gold" />
              <h1 className="text-4xl font-serif font-bold text-gold-dark m-0" style={{ fontFamily: 'var(--serif)' }}>Billing</h1>
            </div>
            <p className="text-slate-500 max-w-lg">
              Manage your credits, allocations, and identity shielding within the Nefertiti ecosystem.
            </p>
          </div>

          <div className="glass p-6 rounded-3xl flex items-center gap-6" style={{ background: 'var(--surface)', border: '1px solid var(--border)' }}>
            <div className="flex items-center gap-4">
              <div className="w-12 h-12 bg-gold-muted rounded-2xl flex items-center justify-center border border-gold/20">
                <TrendingUp size={24} className="text-gold-dark" />
              </div>
              <div>
                <p className="text-[10px] text-slate-400 uppercase tracking-widest font-bold m-0">Current Balance</p>
                <h3 className="text-2xl font-bold text-slate-800 m-0">
                  {balance?.balance.toFixed(2)} <span className="text-sm font-serif italic text-gold-dark">{balance?.currency}</span>
                </h3>
              </div>
            </div>
            <div className="flex flex-col items-end gap-1">
              <button
                type="button"
                disabled
                title="Payment processing is not yet enabled during Beta"
                className="px-6 py-3 bg-slate-200 text-slate-500 rounded-xl font-bold text-xs uppercase tracking-widest cursor-not-allowed"
                style={{ border: 'none', cursor: 'not-allowed' }}
              >
                Top Up (Coming Soon)
              </button>
              <span className="text-[10px] text-slate-400">
                Billing top-ups are disabled during Beta
              </span>
            </div>
          </div>
        </div>

        {/* Plans Grid */}
        <div className="grid grid-cols-1 md:grid-cols-3 gap-8">
          {plans.map((plan, idx) => (
            <motion.div 
              key={plan.name}
              initial={{ opacity: 0, y: 20 }}
              animate={{ opacity: 1, y: 0 }}
              transition={{ delay: idx * 0.1 }}
              className={`glass rounded-[2.5rem] p-8 space-y-8 relative overflow-hidden flex flex-col ${plan.popular ? 'border-gold shadow-gold/20' : ''}`}
              style={{ background: 'var(--surface)', border: plan.popular ? '2px solid var(--gold)' : '1px solid var(--border)', display: 'flex', flexDirection: 'column' }}
            >
              {plan.popular && (
                <div className="absolute top-0 right-0 bg-gold text-white text-[10px] font-bold uppercase tracking-widest px-6 py-2 rounded-bl-3xl">
                  Most Popular
                </div>
              )}

              <div className="space-y-4">
                <div className={`w-14 h-14 rounded-2xl flex items-center justify-center ${plan.name === 'Explorer' ? 'bg-slate-100 text-slate-400' : plan.name === 'Architect' ? 'bg-indigo-100 text-indigo-500' : 'bg-gold-muted text-gold-dark'}`}>
                  {plan.name === 'Explorer' ? <Cpu size={28} /> : plan.name === 'Architect' ? <Zap size={28} /> : <Crown size={28} />}
                </div>
                <div>
                  <h3 className="text-2xl font-serif font-bold text-slate-800 m-0" style={{ fontFamily: 'var(--serif)' }}>{plan.name}</h3>
                  <p className="text-sm text-slate-500 mt-2">{plan.description}</p>
                </div>
                <div className="flex items-baseline gap-1">
                  <span className="text-4xl font-bold text-slate-900">{plan.price}</span>
                  {plan.period && <span className="text-slate-400">{plan.period}</span>}
                </div>
              </div>

              <div className="flex-1 space-y-4" style={{ flex: 1 }}>
                <p className="text-[10px] text-slate-400 uppercase tracking-widest font-bold">What's Included</p>
                <ul className="space-y-3 p-0 list-none">
                  {plan.features.map(feature => (
                    <li key={feature} className="flex items-start gap-3 text-sm text-slate-600">
                      <CheckCircle2 size={18} className="text-gold mt-0.5 flex-shrink-0" />
                      <span>{feature}</span>
                    </li>
                  ))}
                </ul>
              </div>

              <button 
                className={`w-full py-4 rounded-2xl font-bold text-sm uppercase tracking-widest transition-all ${plan.current ? 'bg-slate-100 text-slate-400 cursor-default' : plan.popular ? 'bg-gold-dark text-white shadow-lg' : 'bg-white border-2 border-slate-100 text-slate-800 hover:border-gold/20'}`}
                style={{ cursor: plan.current ? 'default' : 'pointer' }}
              >
                {plan.current ? 'Current Plan' : `Upgrade to ${plan.name}`}
              </button>
            </motion.div>
          ))}
        </div>

        {/* History / Cards */}
        <div className="grid grid-cols-1 lg:grid-cols-2 gap-8">
          <div className="glass rounded-3xl p-8 space-y-6" style={{ background: 'var(--surface)', border: '1px solid var(--border)' }}>
             <div className="flex items-center justify-between">
               <h3 className="text-lg font-bold text-slate-800">Payment Methods</h3>
               <button className="text-xs font-bold text-gold-dark hover:underline" style={{ background: 'none', border: 'none', cursor: 'pointer' }}>+ Add New</button>
             </div>
             <div className="p-5 bg-slate-50 border border-slate-100 rounded-2xl flex items-center justify-between">
               <div className="flex items-center gap-4">
                 <div className="w-12 h-8 bg-[#1a1a1a] rounded flex items-center justify-center text-white font-bold" style={{ fontSize: '10px' }}>VISA</div>
                 <div>
                   <p className="text-sm font-bold text-slate-800 m-0">•••• •••• •••• 4242</p>
                   <p className="text-xs text-slate-400 m-0">Expires 12/28</p>
                 </div>
               </div>
               <div className="px-3 py-1 bg-slate-200 rounded-full text-[10px] font-bold text-slate-500 uppercase tracking-widest">Primary</div>
             </div>
          </div>

          <div className="glass rounded-3xl p-8 space-y-6" style={{ background: 'var(--surface)', border: '1px solid var(--border)' }}>
             <div className="flex items-center gap-2">
                <History size={20} className="text-gold" />
                <h3 className="text-lg font-bold text-slate-800 m-0">Billing History</h3>
             </div>
             <div className="space-y-4">
                {history.length > 0 ? history.map((item) => (
                  <div key={item.id} className="flex items-center justify-between py-3 border-b border-slate-50 last:border-0">
                    <div className="space-y-1">
                      <p className="text-sm font-bold text-slate-800 m-0">{item.description || item.transaction_type}</p>
                      <p className="text-xs text-slate-400 m-0">{new Date(item.created_at * 1000).toLocaleDateString()}</p>
                    </div>
                    <div className="text-right">
                      <p className={`text-sm font-bold m-0 ${item.amount > 0 ? 'text-emerald-600' : 'text-red-500'}`}>
                        {item.amount > 0 ? '+' : ''}{item.amount.toFixed(2)}
                      </p>
                      <div className="flex items-center gap-1 justify-end">
                        <div className="w-1.5 h-1.5 bg-emerald-500 rounded-full"></div>
                        <span className="text-[10px] font-bold text-emerald-500 uppercase tracking-widest">Completed</span>
                      </div>
                    </div>
                  </div>
                )) : (
                  <p className="text-center text-slate-400 py-8 text-sm italic">No transaction history found.</p>
                )}
             </div>
             {history.length > 5 && (
               <button className="w-full flex items-center justify-center gap-2 text-xs font-bold text-slate-400 hover:text-gold-dark transition-colors pt-4" style={{ background: 'none', border: 'none', cursor: 'pointer' }}>
                  Browse Full Billing History
                  <ExternalLink size={12} />
               </button>
             )}
          </div>
        </div>
      </div>
    </div>
  );
};
