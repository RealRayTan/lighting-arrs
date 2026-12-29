import { useEffect, useRef, type PointerEvent } from 'react';
import { stepSpring, type Spring } from '@/components/liquid-glass/engine';
import { pickBackdropPath, tmdbProxyImg } from '@/lib/api';
import type { MediaCard } from '@/lib/types';

export interface MediaCard3DProps {
  card: MediaCard;
  mode?: 'landscape' | 'portrait';
  artSeed?: number;
  inGrid?: boolean;
  onOpen: (card: MediaCard, lockedBackdropPath: string) => void;
}

const TILT_SPRING = { omega: 20, zeta: 0.78 };
const LIFT_SPRING = { omega: 18, zeta: 0.74 };
const MAGNET_SPRING = { omega: 16, zeta: 0.75 };
const LOGO_SPRING = { omega: 14, zeta: 0.72 };

export function MediaCard3D({
  card,
  mode = 'landscape',
  artSeed = 0,
  inGrid = false,
  onOpen,
}: MediaCard3DProps) {
  const frameRef = useRef<HTMLDivElement>(null);
  const animRef = useRef<{
    rx: Spring;
    ry: Spring;
    tx: Spring;
    ty: Spring;
    sc: Spring;
    lx: Spring;
    ly: Spring;
    tRx: number;
    tRy: number;
    tTx: number;
    tTy: number;
    tSc: number;
    tLx: number;
    tLy: number;
    hovering: boolean;
    raf: number;
    last: number;
  }>({
    rx: { x: 0, v: 0 },
    ry: { x: 0, v: 0 },
    tx: { x: 0, v: 0 },
    ty: { x: 0, v: 0 },
    sc: { x: 1, v: 0 },
    lx: { x: 0, v: 0 },
    ly: { x: 0, v: 0 },
    tRx: 0,
    tRy: 0,
    tTx: 0,
    tTy: 0,
    tSc: 1,
    tLx: 0,
    tLy: 0,
    hovering: false,
    raf: 0,
    last: 0,
  });

  useEffect(() => {
    return () => {
      if (animRef.current.raf) cancelAnimationFrame(animRef.current.raf);
    };
  }, []);

  const isPortrait = mode === 'portrait' || card.kind === 'person';
  const pickedBgPath = isPortrait ? '' : pickBackdropPath(card, artSeed);
  const artUrl = isPortrait
    ? tmdbProxyImg(card.posterPath, 'w342')
    : tmdbProxyImg(pickedBgPath || card.posterPath, pickedBgPath ? 'w780' : 'w500');
  const logoUrl = !isPortrait ? tmdbProxyImg(card.logoPath, 'w300') : null;

  const subParts: string[] = [];
  if (card.year) subParts.push(card.year);
  if (card.rating > 0) subParts.push(`★ ${card.rating.toFixed(1)}`);
  if (!subParts.length) {
    subParts.push(card.kind === 'tv' ? '剧集' : card.kind === 'person' ? '影人' : '电影');
  }

  const prefersReducedMotion = () =>
    typeof window !== 'undefined' &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  const wake = () => {
    const a = animRef.current;
    if (a.raf) return;
    a.last = performance.now();
    const tick = (now: number) => {
      const dt = Math.min(0.05, Math.max(0.001, (now - a.last) / 1000));
      a.last = now;
      const m1 = stepSpring(a.rx, a.tRx, TILT_SPRING, dt);
      const m2 = stepSpring(a.ry, a.tRy, TILT_SPRING, dt);
      const m3 = stepSpring(a.tx, a.tTx, MAGNET_SPRING, dt);
      const m4 = stepSpring(a.ty, a.tTy, LIFT_SPRING, dt);
      const m5 = stepSpring(a.sc, a.tSc, LIFT_SPRING, dt);
      const m6 = stepSpring(a.lx, a.tLx, LOGO_SPRING, dt);
      const m7 = stepSpring(a.ly, a.tLy, LOGO_SPRING, dt);
      const el = frameRef.current;
      if (el) {
        el.style.setProperty('--rx', `${a.rx.x.toFixed(2)}deg`);
        el.style.setProperty('--ry', `${a.ry.x.toFixed(2)}deg`);
        el.style.setProperty('--tx', `${a.tx.x.toFixed(2)}px`);
        el.style.setProperty('--ty', `${a.ty.x.toFixed(2)}px`);
        el.style.setProperty('--sc', a.sc.x.toFixed(4));
        el.style.setProperty('--lx', `${a.lx.x.toFixed(2)}px`);
        el.style.setProperty('--ly', `${a.ly.x.toFixed(2)}px`);
      }
      if (m1 || m2 || m3 || m4 || m5 || m6 || m7) {
        a.raf = requestAnimationFrame(tick);
      } else {
        a.raf = 0;
      }
    };
    a.raf = requestAnimationFrame(tick);
  };

  const onPointerEnter = (ev: PointerEvent<HTMLDivElement>) => {
    if (prefersReducedMotion()) return;
    const a = animRef.current;
    a.hovering = true;
    a.tSc = 1.026;
    a.tTy = -5;
    if (ev.pointerType === 'mouse') {
      const el = frameRef.current;
      if (el) {
        const r = el.getBoundingClientRect();
        const px = (ev.clientX - r.left) / Math.max(1, r.width);
        const py = (ev.clientY - r.top) / Math.max(1, r.height);
        el.style.setProperty('--mx', `${(px * 100).toFixed(1)}%`);
        el.style.setProperty('--my', `${(py * 100).toFixed(1)}%`);
      }
    }
    wake();
  };

  const onPointerMove = (ev: PointerEvent<HTMLDivElement>) => {
    const el = frameRef.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    const px = Math.max(0, Math.min(1, (ev.clientX - r.left) / Math.max(1, r.width)));
    const py = Math.max(0, Math.min(1, (ev.clientY - r.top) / Math.max(1, r.height)));
    el.style.setProperty('--mx', `${(px * 100).toFixed(1)}%`);
    el.style.setProperty('--my', `${(py * 100).toFixed(1)}%`);
    if (ev.pointerType !== 'mouse' || prefersReducedMotion()) return;

    const nx = (px - 0.5) * 2;
    const ny = (py - 0.5) * 2;
    const a = animRef.current;
    a.hovering = true;
    a.tRx = -ny * 3.4;
    a.tRy = nx * 3.4;
    a.tTx = nx * 3.5;
    a.tTy = -5 + ny * 2.5;
    a.tSc = 1.026;
    a.tLx = -nx * 5.5;
    a.tLy = -ny * 4.2;
    wake();
  };

  const onPointerDown = () => {
    if (prefersReducedMotion()) return;
    animRef.current.tSc = 0.98;
    wake();
  };

  const onPointerUp = () => {
    if (prefersReducedMotion()) return;
    const a = animRef.current;
    a.tSc = a.hovering ? 1.026 : 1;
    wake();
  };

  const resetTilt = () => {
    const a = animRef.current;
    a.hovering = false;
    a.tRx = 0;
    a.tRy = 0;
    a.tTx = 0;
    a.tTy = 0;
    a.tSc = 1;
    a.tLx = 0;
    a.tLy = 0;
    if (!prefersReducedMotion()) {
      wake();
    }
  };

  const widthClass = inGrid
    ? 'w-full'
    : isPortrait
      ? 'w-[172px] shrink-0'
      : 'w-[288px] sm:w-[304px] shrink-0';

  return (
    <button
      type="button"
      onClick={() => onOpen(card, pickedBgPath)}
      className={`group flex flex-col gap-2 text-left outline-none snap-start ${widthClass}`}
    >
      {/* Liquid Glass Bezel Poster Frame */}
      <div
        ref={frameRef}
        onPointerEnter={onPointerEnter}
        onPointerMove={onPointerMove}
        onPointerDown={onPointerDown}
        onPointerUp={onPointerUp}
        onPointerLeave={resetTilt}
        onPointerCancel={resetTilt}
        className={`relative overflow-hidden rounded-[20px] bg-neutral-200 p-[3px] shadow-[0_14px_32px_-12px_rgba(0,0,0,0.35)] ring-1 ring-black/10 transition-[box-shadow,ring-color] duration-250 ease-out dark:bg-white/[0.08] dark:shadow-[0_18px_40px_-14px_rgba(0,0,0,0.85)] dark:ring-white/20 ${
          isPortrait ? 'aspect-[2/3]' : 'aspect-video'
        } group-hover:ring-white/45 group-hover:shadow-[0_24px_48px_-14px_rgba(0,0,0,0.55)]`}
        style={{
          transform:
            'translate3d(var(--tx, 0px), var(--ty, 0px), 0) scale(var(--sc, 1)) perspective(900px) rotateX(var(--rx, 0deg)) rotateY(var(--ry, 0deg))',
          backgroundImage:
            'linear-gradient(145deg, rgba(255,255,255,0.48) 0%, rgba(255,255,255,0.10) 38%, rgba(255,255,255,0.04) 68%, rgba(255,255,255,0.28) 100%)',
        }}
      >
        <div className="relative size-full overflow-hidden rounded-[17px] bg-neutral-900">
          {artUrl ? (
            <img
              src={artUrl}
              alt={card.title}
              width={isPortrait ? 342 : 780}
              height={isPortrait ? 513 : 439}
              loading="lazy"
              decoding="async"
              className="block size-full object-cover object-[center_18%] transition-transform duration-500 ease-out motion-reduce:transition-none group-hover:scale-105 motion-reduce:group-hover:scale-100"
            />
          ) : (
            <div className="grid size-full place-items-center p-4 text-center text-sm font-semibold text-white/65">
              {card.title}
            </div>
          )}

          {/* Inner Crystal Specular Glass Rim (Fresnel edge thickness) */}
          <div
            className="pointer-events-none absolute inset-0 rounded-[17px]"
            style={{
              boxShadow:
                'inset 0 1.5px 1px rgba(255,255,255,0.45), inset 0 -1px 1px rgba(255,255,255,0.16), inset 1px 0 1px rgba(255,255,255,0.18), inset -1px 0 1px rgba(255,255,255,0.12)',
            }}
          />

          {/* Interactive Pointer Specular Sheen */}
          <div
            className="pointer-events-none absolute inset-0 opacity-0 transition-opacity duration-300 group-hover:opacity-100"
            style={{
              background:
                'radial-gradient(340px circle at var(--mx, 50%) var(--my, 30%), rgba(255,255,255,0.28), transparent 56%)',
            }}
          />

          {/* Floating Liquid Glass Rating Pill on Hover */}
          {card.rating > 0 && (
            <div className="pointer-events-none absolute top-2.5 right-2.5 rounded-full border border-white/30 bg-black/35 px-2 py-0.5 text-[11px] font-semibold tabular-nums text-white opacity-0 shadow-[inset_0_1px_0_rgba(255,255,255,0.4)] backdrop-blur-md transition-opacity duration-200 group-hover:opacity-100">
              ★ {card.rating.toFixed(1)}
            </div>
          )}

          {!isPortrait && (
            <div
              className="pointer-events-none absolute inset-x-0 bottom-0 h-[56%]"
              style={{
                background:
                  'linear-gradient(to top, rgba(0,0,0,0.82) 0%, rgba(0,0,0,0.26) 55%, transparent 100%)',
              }}
            />
          )}

          {logoUrl && (
            <img
              src={logoUrl}
              alt=""
              loading="lazy"
              decoding="async"
              className="pointer-events-none absolute bottom-3 left-3.5 max-h-11 max-w-[64%] object-contain object-left-bottom drop-shadow-[0_4px_14px_rgba(0,0,0,0.85)]"
              style={{
                transform: 'translate3d(var(--lx, 0px), var(--ly, 0px), 0)',
              }}
            />
          )}
        </div>
      </div>

      <div className="flex w-full min-w-0 flex-col gap-0.5 px-1">
        <div
          title={card.title}
          className="truncate text-[13.5px] font-semibold leading-snug text-neutral-900 dark:text-white/92"
        >
          {card.title}
        </div>
        <div
          title={subParts.join(' · ')}
          className="truncate text-xs leading-snug tabular-nums text-neutral-500 dark:text-white/55"
        >
          {subParts.join(' · ')}
        </div>
      </div>
    </button>
  );
}
