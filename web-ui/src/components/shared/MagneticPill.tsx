import { useEffect, useRef, type ButtonHTMLAttributes, type PointerEvent } from 'react';
import { stepSpring, type Spring } from '@/components/liquid-glass/engine';

export interface MagneticPillProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  /** Maximum magnetic offset in px (default 4). Kept subtle so targeting stays crisp. */
  maxOffset?: number;
}

const MAGNET_SPRING = { omega: 18, zeta: 0.7 };

export function MagneticPill({
  maxOffset = 4,
  className = '',
  onPointerMove,
  onPointerLeave,
  onPointerCancel,
  style,
  children,
  ...rest
}: MagneticPillProps) {
  const btnRef = useRef<HTMLButtonElement>(null);
  const animRef = useRef<{
    sx: Spring;
    sy: Spring;
    tx: number;
    ty: number;
    raf: number;
    last: number;
  }>({
    sx: { x: 0, v: 0 },
    sy: { x: 0, v: 0 },
    tx: 0,
    ty: 0,
    raf: 0,
    last: 0,
  });

  useEffect(() => {
    return () => {
      if (animRef.current.raf) cancelAnimationFrame(animRef.current.raf);
    };
  }, []);

  const wake = () => {
    const a = animRef.current;
    if (a.raf) return;
    a.last = performance.now();
    const tick = (now: number) => {
      const dt = Math.min(0.05, Math.max(0.001, (now - a.last) / 1000));
      a.last = now;
      const mx = stepSpring(a.sx, a.tx, MAGNET_SPRING, dt);
      const my = stepSpring(a.sy, a.ty, MAGNET_SPRING, dt);
      const el = btnRef.current;
      if (el) {
        if (mx || my) {
          el.style.transform = `translate3d(${a.sx.x.toFixed(2)}px, ${a.sy.x.toFixed(2)}px, 0)`;
        } else {
          el.style.transform = '';
        }
      }
      if (mx || my) {
        a.raf = requestAnimationFrame(tick);
      } else {
        a.raf = 0;
      }
    };
    a.raf = requestAnimationFrame(tick);
  };

  const handlePointerMove = (ev: PointerEvent<HTMLButtonElement>) => {
    onPointerMove?.(ev);
    if (ev.pointerType !== 'mouse') return;
    if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    const el = btnRef.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    const nx = ((ev.clientX - r.left) / Math.max(1, r.width) - 0.5) * 2;
    const ny = ((ev.clientY - r.top) / Math.max(1, r.height) - 0.5) * 2;
    animRef.current.tx = Math.max(-1, Math.min(1, nx)) * maxOffset;
    animRef.current.ty = Math.max(-1, Math.min(1, ny)) * maxOffset;
    wake();
  };

  const reset = () => {
    animRef.current.tx = 0;
    animRef.current.ty = 0;
    wake();
  };

  return (
    <button
      ref={btnRef}
      type="button"
      onPointerMove={handlePointerMove}
      onPointerLeave={(ev) => {
        onPointerLeave?.(ev);
        reset();
      }}
      onPointerCancel={(ev) => {
        onPointerCancel?.(ev);
        reset();
      }}
      className={className}
      style={style}
      {...rest}
    >
      {children}
    </button>
  );
}
