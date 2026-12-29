import { Monitor, Moon, PanelLeft, Search, Sun } from 'lucide-react';
import {
  GlassButtonGroup,
  GlassButtonGroupItem,
  GlassButtonGroupSeparator,
} from '@/components/liquid-glass';
import { VIEW_LABELS } from '@/lib/format';
import type { NavView, StackSnapshot, ThemeMode } from '@/lib/types';

export interface FloatingHeaderProps {
  view: NavView;
  sidebarOpen: boolean;
  status: StackSnapshot | null;
  themeMode: ThemeMode;
  isDark: boolean;
  onToggleSidebar: () => void;
  onOpenSpotlight: () => void;
  onGoEngines: () => void;
  onCycleTheme: () => void;
}

export function FloatingHeader({
  view,
  sidebarOpen,
  status,
  themeMode,
  isDark,
  onToggleSidebar,
  onOpenSpotlight,
  onGoEngines,
  onCycleTheme,
}: FloatingHeaderProps) {
  const services = status?.services || [];
  const running = services.filter((s) => s.state?.kind === 'running').length;
  const starting = services.filter((s) => s.state?.kind === 'starting').length;
  const sleeping = services.filter((s) => s.state?.kind === 'sleeping').length;
  const crashed = services.filter((s) => s.state?.kind === 'crashed').length;

  let dotClass = 'bg-neutral-400';
  let chipText = `休眠 0/${services.length || 2}`;
  if (crashed > 0) {
    dotClass = 'bg-[#ff453a] shadow-[0_0_10px_rgba(255,69,58,0.75)]';
    chipText = `异常 ${running}/${services.length || 2}`;
  } else if (running === services.length && running > 0) {
    dotClass = 'bg-[#30d158] shadow-[0_0_10px_rgba(48,209,88,0.75)]';
    chipText = `运行 ${running}/${services.length}`;
  } else if (running > 0 || starting > 0) {
    dotClass = 'bg-[#ff9f0a] shadow-[0_0_10px_rgba(255,159,10,0.75)]';
    chipText = starting > 0 ? `唤醒中 ${running}/${services.length}` : `按需 ${running}/${services.length}`;
  } else if (sleeping > 0) {
    dotClass = 'bg-sky-400 shadow-[0_0_10px_rgba(56,189,248,0.65)]';
    chipText = '自动休眠';
  }

  const themeReveal =
    themeMode === 'system' ? '跟随系统' : themeMode === 'dark' ? '深色' : '浅色';
  const headerTint = isDark ? 0.56 : 0.74;

  return (
    <header className="pointer-events-none fixed inset-x-0 top-0 z-50 flex items-center justify-between px-4 py-4 sm:px-6">
      <div
        className={`pointer-events-auto transition-all duration-200 ${
          sidebarOpen ? 'pointer-events-none -translate-x-2 scale-95 opacity-0' : 'opacity-100'
        }`}
      >
        <GlassButtonGroup material="clear" tint={headerTint} size="md" aria-label="主导航入口">
          <GlassButtonGroupItem
            id="nav-trigger"
            onClick={onToggleSidebar}
            aria-label="展开导航侧边栏"
            aria-expanded={sidebarOpen}
          >
            <PanelLeft className="size-4" strokeWidth={2.25} />
            <span className="ml-2">{VIEW_LABELS[view]}</span>
          </GlassButtonGroupItem>
        </GlassButtonGroup>
      </div>

      <div className="pointer-events-auto">
        <GlassButtonGroup material="clear" tint={headerTint} size="md" aria-label="快捷工具与引擎状态">
          <GlassButtonGroupItem
            id="open-spotlight-btn"
            reveal="搜索 /"
            onClick={onOpenSpotlight}
          >
            <Search className="size-4" strokeWidth={2.25} />
          </GlassButtonGroupItem>
          <GlassButtonGroupSeparator />
          <GlassButtonGroupItem
            id="engine-status-chip"
            onClick={onGoEngines}
            aria-label="查看引擎与自动休眠状态"
          >
            <span className={`mr-2 inline-block size-2 rounded-full ${dotClass}`} />
            <span className="text-[13px] font-medium whitespace-nowrap tabular-nums">{chipText}</span>
          </GlassButtonGroupItem>
          <GlassButtonGroupSeparator />
          <GlassButtonGroupItem
            reveal={themeReveal}
            onClick={onCycleTheme}
            aria-label={`切换主题，当前：${themeReveal}`}
          >
            {themeMode === 'system' ? (
              <Monitor className="size-4" strokeWidth={2.25} />
            ) : themeMode === 'dark' ? (
              <Moon className="size-4" strokeWidth={2.25} />
            ) : (
              <Sun className="size-4" strokeWidth={2.25} />
            )}
          </GlassButtonGroupItem>
        </GlassButtonGroup>
      </div>
    </header>
  );
}
