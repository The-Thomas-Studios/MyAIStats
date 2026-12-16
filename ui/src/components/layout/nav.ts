import {
  Activity,
  Building2,
  FileText,
  CalendarClock,
  Coins,
  FolderGit2,
  Gauge,
  Gift,
  LayoutDashboard,
  ListTree,
  Settings,
  Trophy,
  Boxes,
  Bot,
  PiggyBank,
  HeartPulse,
  type LucideIcon,
} from "lucide-react";

export interface NavItem {
  path: string;
  key: string;
  icon: LucideIcon;
  /** Shows the global filter bar. */
  filters: boolean;
}

export const NAV: NavItem[][] = [
  [
    { path: "/", key: "overview", icon: LayoutDashboard, filters: true },
    { path: "/tokens", key: "tokens", icon: Coins, filters: true },
    { path: "/tools", key: "tools", icon: Boxes, filters: true },
    { path: "/savings", key: "savings", icon: PiggyBank, filters: true },
    { path: "/agents", key: "agents", icon: Bot, filters: true },
    { path: "/efficiency", key: "efficiency", icon: HeartPulse, filters: true },
    { path: "/time", key: "time", icon: CalendarClock, filters: true },
    { path: "/projects", key: "projects", icon: FolderGit2, filters: true },
    { path: "/sessions", key: "sessions", icon: ListTree, filters: true },
  ],
  [
    { path: "/limits", key: "limits", icon: Gauge, filters: false },
    { path: "/wrapped", key: "wrapped", icon: Gift, filters: false },
    { path: "/city", key: "city", icon: Building2, filters: false },
    { path: "/reports", key: "reports", icon: FileText, filters: false },
    { path: "/achievements", key: "achievements", icon: Trophy, filters: false },
  ],
  [
    { path: "/sources", key: "sources", icon: Activity, filters: false },
    { path: "/settings", key: "settings", icon: Settings, filters: false },
  ],
];

export const ALL_NAV = NAV.flat();
