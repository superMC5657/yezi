import { useRef, useState } from 'react';
import { ChevronLeft, ChevronRight, Minus, Plus, X } from 'lucide-react';
import { CopyIcon } from '../../tauri/src/components/CopyIcon';
import { ModalShell } from '../../tauri/src/components/ModalShell';
import { useCopy } from '../../tauri/src/components/useCopy';
import { copyOut } from './project';
import { shared } from './i18n';

export interface Gallery { images: { src: string; alt: string }[]; index: number }

const MAX_ZOOM = 8;
const MAX_COPY_PIXELS = 4_000_000;
const SWIPE = 60;
const still = { zoom: 1, x: 0, y: 0 };
type View = typeof still;
interface Point { x: number; y: number }

/** Keeps part of the picture on screen however far it is dragged. */
function bound({ zoom, x, y }: View, stage: HTMLElement): View {
  zoom = Math.min(MAX_ZOOM, Math.max(1, zoom));
  const limit = (value: number, size: number) => Math.min(size * (zoom - 1) / 2, Math.max(-size * (zoom - 1) / 2, value));
  return { zoom, x: limit(x, stage.clientWidth), y: limit(y, stage.clientHeight) };
}

/** PNG of the displayed picture, reduced when the original is too large for the clipboard. */
async function picture(image: HTMLImageElement) {
  if (!image.complete) await image.decode();
  const { naturalWidth: width, naturalHeight: height } = image;
  if (!width || !height) throw Error('empty image');
  const scale = Math.min(1, Math.sqrt(MAX_COPY_PIXELS / (width * height)));
  const canvas = document.createElement('canvas');
  canvas.width = Math.max(1, Math.round(width * scale));
  canvas.height = Math.max(1, Math.round(height * scale));
  canvas.getContext('2d')!.drawImage(image, 0, 0, canvas.width, canvas.height);
  return canvas.toDataURL('image/png').split(',')[1];
}

export function ImagePreview({ gallery, clipboard }: { gallery: Gallery; clipboard: boolean }) {
  const close = () => history.back();
  const [index, setIndex] = useState(gallery.index);
  const [view, setView] = useState(still);
  const { copiedKey, failedKey, reset, copy } = useCopy();
  const stage = useRef<HTMLDivElement>(null);
  const shown = useRef<HTMLImageElement>(null);
  const fingers = useRef(new Map<number, Point>());
  /** Travel of a single finger since it touched an unscaled picture. */
  const swipe = useRef<number | null>(null);
  const { images } = gallery;
  const image = images[index];

  function change(step: number) {
    setIndex((index + step + images.length) % images.length);
    setView(still);
    reset();
  }
  const scale = (factor: number) => setView(now => bound({ ...now, zoom: now.zoom * factor }, stage.current!));

  function move(event: React.PointerEvent) {
    const before = fingers.current.get(event.pointerId);
    if (!before) return;
    const after = { x: event.clientX, y: event.clientY };
    const other = [...fingers.current].find(([id]) => id !== event.pointerId)?.[1];
    fingers.current.set(event.pointerId, after);
    const box = stage.current!.getBoundingClientRect();
    // The interface scale enlarges what one CSS pixel covers on screen.
    const unit = box.width / stage.current!.clientWidth || 1;
    if (other) {
      swipe.current = null;
      const ratio = Math.hypot(after.x - other.x, after.y - other.y) / (Math.hypot(before.x - other.x, before.y - other.y) || 1);
      const middle = (point: Point) => ({
        x: ((point.x + other.x) / 2 - box.left - box.width / 2) / unit,
        y: ((point.y + other.y) / 2 - box.top - box.height / 2) / unit,
      });
      const from = middle(before), to = middle(after);
      setView(now => {
        const zoom = Math.min(MAX_ZOOM, Math.max(1, now.zoom * ratio));
        const grown = zoom / now.zoom;
        // The point between the fingers stays between them.
        return bound({ zoom, x: to.x - (from.x - now.x) * grown, y: to.y - (from.y - now.y) * grown }, stage.current!);
      });
    } else {
      if (swipe.current !== null) swipe.current += after.x - before.x;
      setView(now => bound({
        ...now, x: now.x + (after.x - before.x) / unit, y: now.y + (after.y - before.y) / unit,
      }, stage.current!));
    }
  }

  function lift(event: React.PointerEvent) {
    if (!fingers.current.delete(event.pointerId)) return;
    const travel = swipe.current;
    swipe.current = null;
    if (event.type === 'pointerup' && travel !== null && Math.abs(travel) > SWIPE && images.length > 1) change(travel > 0 ? -1 : 1);
  }

  const button = (name: 'prev' | 'next' | 'zoom_out' | 'zoom_in', Icon: typeof Plus, act: () => void, disabled = false) =>
    <button className="btn-fluent btn-ghost btn-icon-only" aria-label={shared('readme', name)} disabled={disabled} onClick={act}>
      <Icon aria-hidden="true" />
    </button>;

  return <ModalShell size="xl" fillHeight onClose={close} ariaLabel={shared('readme', 'preview')} panelClassName="image-preview">
    <header className="modal-header">
      <h2 className="modal-title" aria-live="polite">{index + 1} / {images.length}</h2>
      <button className="btn-fluent btn-ghost btn-icon-only" aria-label={shared('readme', 'close')} onClick={close}><X aria-hidden="true" /></button>
    </header>
    <div className="readme-image-stage" ref={stage} tabIndex={0}
      onKeyDown={event => {
        if (images.length < 2) return;
        if (event.key === 'ArrowLeft') change(-1);
        if (event.key === 'ArrowRight') change(1);
      }}
      onDoubleClick={() => setView(now => now.zoom > 1 ? still : { ...still, zoom: 2 })}
      onPointerDown={event => {
        if (fingers.current.size > 1) return;
        event.currentTarget.setPointerCapture?.(event.pointerId);
        swipe.current = fingers.current.size || view.zoom > 1 ? null : 0;
        fingers.current.set(event.pointerId, { x: event.clientX, y: event.clientY });
      }}
      onPointerMove={move} onPointerUp={lift} onPointerCancel={lift} onLostPointerCapture={lift}>
      <img ref={shown} draggable={false} src={image.src} alt={image.alt}
        style={{ transform: `translate(${view.x}px, ${view.y}px) scale(${view.zoom})` }} />
    </div>
    <div className="readme-preview-tools">
      {button('prev', ChevronLeft, () => change(-1), images.length < 2)}
      {button('next', ChevronRight, () => change(1), images.length < 2)}
      {button('zoom_out', Minus, () => scale(0.8), view.zoom <= 1)}
      <button className="btn-fluent btn-ghost" aria-label={shared('readme', 'reset')} onClick={() => setView(still)}>{Math.round(view.zoom * 100)}%</button>
      {button('zoom_in', Plus, () => scale(1.25), view.zoom >= MAX_ZOOM)}
      {clipboard && <button className="btn-fluent btn-ghost" aria-label={copiedKey ? shared('readme', 'copied') : undefined}
        onClick={() => void copy('image', async () => copyOut({ image: await picture(shown.current!) }))}>
        <CopyIcon copied={!!copiedKey} size={16} />{failedKey ? shared('readme', 'failed') : shared('readme', 'copy_image')}
      </button>}
    </div>
  </ModalShell>;
}
