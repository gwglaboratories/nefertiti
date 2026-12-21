import { BrowserRouter, Routes, Route, Navigate } from 'react-router-dom';
import { Login } from './components/Login';
import { Register } from './components/Register';
import { LandingPage } from './components/LandingPage';
import { PrivacyPolicy } from './components/PrivacyPolicy';
import { Profile } from './components/Profile';
import { Dashboard } from './components/Dashboard';
import { Billing } from './components/Billing';
import { Credentials } from './components/Credentials';
import { AdminUsers } from './components/AdminUsers';
import { SecurityMonitor } from './components/SecurityMonitor';
import { PublicDemo } from './components/PublicDemo';
import { OurMission } from './components/public/OurMission';
import { ContactUs } from './components/public/ContactUs';
import { DownloadPage } from './components/public/DownloadPage';
import { BetaSignup } from './components/public/BetaSignup';
import { TermsOfService } from './components/public/TermsOfService';
import { AuthService } from './services/auth.service';

const ProtectedRoute = ({ children }: { children: React.ReactNode }) => {
  const user = AuthService.getUser();
  const token = AuthService.getToken();
  if (!user || !token) return <Navigate to="/login" replace />;
  return <>{children}</>;
};

const AdminRoute = ({ children }: { children: React.ReactNode }) => {
  const user = AuthService.getUser();
  const token = AuthService.getToken();
  if (!user || !token) return <Navigate to="/login" replace />;
  if (!user.is_admin && user.role !== 'admin') {
    return <Navigate to="/dashboard" replace />;
  }
  return <>{children}</>;
};

function App() {
  return (
    <BrowserRouter>
      <Routes>
        {/* Public site */}
        <Route path="/" element={<LandingPage />} />
        <Route path="/our-mission" element={<OurMission />} />
        <Route path="/contact-us" element={<ContactUs />} />
        <Route path="/privacy-policy" element={<PrivacyPolicy />} />
        <Route path="/terms-of-service" element={<TermsOfService />} />
        <Route path="/download" element={<DownloadPage />} />
        <Route path="/chat-with-nefertiti" element={<Navigate to="/download" replace />} />
        <Route path="/closed-beta-waitlist-signup" element={<BetaSignup key="closed" kind="closed" />} />
        <Route path="/open-beta-waitlist-signup" element={<BetaSignup key="open" kind="open" />} />
        {/* Legacy aliases */}
        <Route path="/landing" element={<Navigate to="/" replace />} />
        <Route path="/privacy" element={<Navigate to="/privacy-policy" replace />} />
        <Route path="/terms" element={<Navigate to="/terms-of-service" replace />} />
        <Route path="/demo" element={<PublicDemo />} />
        <Route path="/demo-chat" element={<PublicDemo />} />
        <Route path="/login" element={<Login />} />
        <Route path="/register" element={<Register />} />
        <Route path="/dashboard" element={<ProtectedRoute><Dashboard /></ProtectedRoute>} />
        <Route path="/profile" element={<ProtectedRoute><Profile /></ProtectedRoute>} />
        <Route path="/billing" element={<ProtectedRoute><Billing /></ProtectedRoute>} />
        <Route path="/billing/success" element={<ProtectedRoute><Billing /></ProtectedRoute>} />
        <Route path="/credentials" element={<ProtectedRoute><Credentials /></ProtectedRoute>} />
        <Route path="/admin" element={<AdminRoute><AdminUsers /></AdminRoute>} />
        <Route path="/admin/users" element={<AdminRoute><AdminUsers /></AdminRoute>} />
        <Route path="/security" element={<AdminRoute><SecurityMonitor /></AdminRoute>} />
        <Route path="*" element={<Navigate to="/" replace />} />
      </Routes>
    </BrowserRouter>
  );
}

export default App;
