import React, { lazy, Suspense } from "react";
import ReactDOM from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createHashRouter, RouterProvider } from "react-router-dom";
import "./index.css";
import "./i18n";
import { AppShell } from "@/components/layout/AppShell";
import { applyTheme } from "@/hooks/theme";
import { Skeleton } from "@/components/ui/misc";
import Overview from "@/pages/Overview";

const Tokens = lazy(() => import("@/pages/Tokens"));
const Tools = lazy(() => import("@/pages/Tools"));
const Savings = lazy(() => import("@/pages/Savings"));
const Agents = lazy(() => import("@/pages/Agents"));
const Efficiency = lazy(() => import("@/pages/Efficiency"));
const Time = lazy(() => import("@/pages/Time"));
const Projects = lazy(() => import("@/pages/Projects"));
const Sessions = lazy(() => import("@/pages/Sessions"));
const Limits = lazy(() => import("@/pages/Limits"));
const Wrapped = lazy(() => import("@/pages/Wrapped"));
const City = lazy(() => import("@/pages/City"));
const Reports = lazy(() => import("@/pages/Reports"));
const Achievements = lazy(() => import("@/pages/Achievements"));
const Sources = lazy(() => import("@/pages/Sources"));
const Settings = lazy(() => import("@/pages/Settings"));

applyTheme("dark");

const qc = new QueryClient({
  defaultOptions: { queries: { staleTime: 15_000, refetchOnWindowFocus: false, retry: 1 } },
});

function PageFallback() {
  return (
    <div className="space-y-4" aria-busy="true">
      <Skeleton className="h-8 w-48" />
      <div className="grid grid-cols-4 gap-4">
        {[0, 1, 2, 3].map((i) => (
          <Skeleton key={i} className="h-28" />
        ))}
      </div>
      <Skeleton className="h-80" />
    </div>
  );
}

const page = (el: React.ReactNode) => <Suspense fallback={<PageFallback />}>{el}</Suspense>;

const router = createHashRouter([
  {
    element: <AppShell />,
    children: [
      { path: "/", element: <Overview /> },
      { path: "/tokens", element: page(<Tokens />) },
      { path: "/tools", element: page(<Tools />) },
      { path: "/savings", element: page(<Savings />) },
      { path: "/agents", element: page(<Agents />) },
      { path: "/efficiency", element: page(<Efficiency />) },
      { path: "/time", element: page(<Time />) },
      { path: "/projects", element: page(<Projects />) },
      { path: "/sessions", element: page(<Sessions />) },
      { path: "/limits", element: page(<Limits />) },
      { path: "/wrapped", element: page(<Wrapped />) },
      { path: "/city", element: page(<City />) },
      { path: "/reports", element: page(<Reports />) },
      { path: "/achievements", element: page(<Achievements />) },
      { path: "/sources", element: page(<Sources />) },
      { path: "/settings", element: page(<Settings />) },
    ],
  },
]);

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <QueryClientProvider client={qc}>
      <RouterProvider router={router} />
    </QueryClientProvider>
  </React.StrictMode>,
);
