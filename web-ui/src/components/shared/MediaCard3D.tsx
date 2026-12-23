import { useRef, useState, type PointerEvent } from 'react';
import { pickBackdropPath, tmdbProxyImg } from '@/lib/api';
import type { MediaCard } from '@/lib/types';

export interface MediaCard3DProps {
  card: MediaCard;
  mode?: 'landscape' | 'portrait';
  artSeed?: number;
  inGrid?: boolean;
  onOpen: (card: MediaCard, lockedBackdropPath: string) => void;
}

export function MediaCard3D({
  card,
  mode = 'landscape',
  artSeed = 0,
  inGrid = false,
  onOpen,
}: MediaCard3DProps) {
  const frameRef = useRef<HTMLDivElement>(null);
  const rafRef = useRef(0);
  const [tilting, setTilting] = useState(false);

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

  const onPointerMove = (ev: PointerEvent<HTMLDivElement>) => {
    const el = frameRef.current;
    if (!el || rafRef.current) return;
    const { clientX, clientY } = ev;
    rafRef.current = requestAnimationFrame(() => {
      rafRef.current = 0;
      const r = el.getBoundingClientRect();
      const px = (clientX - r.left) / r.width;
      const py = (clientY - r.top) / r.height;
      const nx = (px - 0.5) * 2;
      const ny = (py - 0.5) * 2;
      el.style.setProperty('--mx', `${(px * 100).toFixed(1)}%`);
      el.style.setProperty('--my', `${(py * 100).toFixed(1)}%`);
      el.style.setProperty('--rx', `${(-ny * 3.2).toFixed(2)}deg`);
      el.style.setProperty('--ry', `${(nx * 3.2).toFixed(2)}deg`);
      el.style.setProperty('--lx', `${(-nx * 5).toFixed(1)}px`);
      el.style.setProperty('--ly', `${(-ny * 4).toFixed(1)}px`);
    });
  };

  const resetTilt = () => {
    setTilting(false);
    const el = frameRef.current;
    if (!el) return;
    el.style.setProperty('--rx', '0deg');
    el.style.setProperty('--ry', '0deg');
    el.style.setProperty('--lx', '0px');
    el.style.setProperty('--ly', '0px');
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
        onPointerEnter={() => setTilting(true)}
        onPointerMove={onPointerMove}
        onPointerLeave={resetTilt}
        className={`relative overflow-hidden rounded-[20px] bg-neutral-200 p-[3px] shadow-[0_14px_32px_-12px_rgba(0,0,0,0.35)] ring-1 ring-black/10 dark:bg-white/[0.08] dark:shadow-[0_18px_40px_-14px_rgba(0,0,0,0.85)] dark:ring-white/20 ${
          isPortrait ? 'aspect-[2/3]' : 'aspect-video'
        } ${
          tilting
            ? 'transition-[box-shadow] duration-150'
            : 'transition-all duration-300 ease-out'
        } group-hover:-translate-y-1.5 group-hover:scale-[1.028] group-hover:ring-white/45 group-hover:shadow-[0_24px_48px_-14px_rgba(0,0,0,0.55)] group-active:scale-[0.98]`}
        style={{
          transform:
            'perspective(900px) rotateX(var(--rx, 0deg)) rotateY(var(--ry, 0deg))',
          backgroundImage:
            'linear-gradient(145deg, rgba(255,255,255,0.48) 0%, rgba(255,255,255,0.10) 38%, rgba(255,255,255,0.04) 68%, rgba(255,255,255,0.28) 100%)',
        }}
      >
        <div className="relative size-full overflow-hidden rounded-[17px] bg-neutral-900">
          {artUrl ? (
            <img
              src={artUrl}
              alt={card.title}
              loading="lazy"
              decoding="async"
              className="size-full object-cover object-[center_18%] transition-transform duration-500 group-hover:scale-105"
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
            <div className="pointer-events-none absolute top-2.5 right-2.5 rounded-full border border-white/30 bg-black/35 px-2 py-0.5 text-[11px] font-semibold text-white opacity-0 shadow-[inset_0_1px_0_rgba(255,255,255,0.4)] backdrop-blur-md transition-opacity duration-200 group-hover:opacity-100">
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

      <div className="flex flex-col gap-0.5 px-1">
        <div className="truncate text-[13.5px] font-semibold text-neutral-900 dark:text-white/92">
          {card.title}
        </div>
        <div className="truncate text-xs text-neutral-500 dark:text-white/55">
          {subParts.join(' · ')}
        </div>
      </div>
    </button>
  );
}
