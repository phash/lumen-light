import { AuthProvider } from "react-oidc-context";
import { BrowserRouter, Navigate, Route, Routes } from "react-router-dom";

import MatomoRouteTracker from "./analytics/MatomoRouteTracker";
import { oidcConfig } from "./auth/config";
import Callback from "./auth/Callback";
import RequireAdmin from "./auth/RequireAdmin";
import RequireAuth from "./auth/RequireAuth";
import Header from "./components/Header";
import Account from "./pages/Account";
import Admin from "./pages/Admin";
import Datenschutz from "./pages/Datenschutz";
import Download from "./pages/Download";
import Impressum from "./pages/Impressum";
import Landing from "./pages/Landing";
import Login from "./pages/Login";
import Marketplace from "./pages/Marketplace";
import NotFound from "./pages/NotFound";
import Register from "./pages/Register";

/**
 * Alle Routen der Web-Seite. N9: Editor und Bibliothek gibt es nur noch in
 * der Desktop-App; alte Lesezeichen auf /editor bzw. /library landen im
 * Marketplace (Query wie ?image=<id> faellt dabei weg).
 */
export function AppRoutes() {
  return (
    <Routes>
      <Route path="/" element={<Landing lang="de" />} />
      <Route path="/en" element={<Landing lang="en" />} />
      <Route path="/login" element={<Login />} />
      <Route path="/register" element={<Register />} />
      <Route path="/callback" element={<Callback />} />
      <Route path="/datenschutz" element={<Datenschutz />} />
      <Route path="/impressum" element={<Impressum />} />
      <Route path="/editor/*" element={<Navigate to="/marketplace" replace />} />
      <Route path="/library/*" element={<Navigate to="/marketplace" replace />} />
      {/* Marketplace ist oeffentlich (SEO, ohne Konto stoebern und als YAML
          herunterladen). Melden gated selbst ueber den Login. */}
      <Route path="/marketplace" element={<Marketplace />} />
      <Route path="/download" element={<Download />} />
      <Route
        path="/account"
        element={
          <RequireAuth>
            <Account />
          </RequireAuth>
        }
      />
      <Route
        path="/admin"
        element={
          <RequireAdmin>
            <Admin />
          </RequireAdmin>
        }
      />
      <Route path="*" element={<NotFound />} />
    </Routes>
  );
}

export default function App() {
  return (
    <AuthProvider {...oidcConfig}>
      <BrowserRouter>
        <MatomoRouteTracker />
        <Header />
        <main>
          <AppRoutes />
        </main>
      </BrowserRouter>
    </AuthProvider>
  );
}
