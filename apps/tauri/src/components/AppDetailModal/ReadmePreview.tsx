import { useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ChevronLeft, ChevronRight, Minus, Plus, X } from 'lucide-react';
import { CopyIcon } from '../CopyIcon';
import { useCopy } from '../useCopy';
import { ModalShell } from '../ModalShell';

export interface Gallery {
  images: HTMLImageElement[];
  index: number;
}

export function ReadmePreview({ gallery, close }: { gallery: Gallery; close: () => void }) {
  const { t } = useTranslation();
  const [index, setIndex] = useState(gallery.index);
  const [zoom, setZoom] = useState(1);
  const { copiedKey, failedKey, reset, copy } = useCopy();
  const pan = useRef<{ x: number; y: number } | null>(null);
  const viewport = useRef<HTMLDivElement>(null);
  const displayed = useRef<HTMLImageElement>(null);
  const image = gallery.images[index];
  const change = (step: number) => {
    setIndex((index + step + gallery.images.length) % gallery.images.length);
    setZoom(1);
    reset();
    viewport.current?.scrollTo(0, 0);
  };
  const scale = (factor: number) => setZoom(z => Math.min(8, Math.max(0.5, z * factor)));
  const copyImage = () => copy('image', async signal => {
    const source = displayed.current;
    if (!source) return;
    if (!source.complete) await source.decode();
    if (signal.aborted || !source.isConnected) return;
    const canvas = document.createElement('canvas');
    canvas.width = source.naturalWidth;
    canvas.height = source.naturalHeight;
    canvas.getContext('2d')!.drawImage(source, 0, 0);
    const png = await new Promise<Blob>((resolve, reject) =>
      canvas.toBlob(blob => blob ? resolve(blob) : reject(), 'image/png'));
    if (signal.aborted || !source.isConnected) return;
    await navigator.clipboard.write([new ClipboardItem({ 'image/png': png })]);
  });
  return (
    <ModalShell layer="top" size="xl" fillHeight onClose={close} ariaLabel={t('readme.preview')}>
      <div className="readme-preview-tools">
        <button type="button" className="btn-fluent btn-compact" disabled={gallery.images.length < 2}
          aria-label={t('readme.prev')} onClick={() => change(-1)}><ChevronLeft size={16} /></button>
        <span>{index + 1} / {gallery.images.length}</span>
        <button type="button" className="btn-fluent btn-compact" disabled={gallery.images.length < 2}
          aria-label={t('readme.next')} onClick={() => change(1)}><ChevronRight size={16} /></button>
        <button type="button" className="btn-fluent btn-compact" aria-label={t('readme.zoom_out')} onClick={() => scale(0.8)}><Minus size={16} /></button>
        <button type="button" className="btn-fluent btn-compact" aria-label={t('readme.reset')} onClick={() => setZoom(1)}>{Math.round(zoom * 100)}%</button>
        <button type="button" className="btn-fluent btn-compact" aria-label={t('readme.zoom_in')} onClick={() => scale(1.25)}><Plus size={16} /></button>
        <button type="button" className="btn-fluent btn-compact" onClick={() => void copyImage()}
          aria-label={copiedKey ? t('readme.copied') : undefined}>
          <CopyIcon copied={!!copiedKey} />
          {failedKey ? t('readme.failed') : t('readme.copy_image')}
        </button>
        <button type="button" className="btn-fluent btn-compact" aria-label={t('readme.close')} onClick={close}><X size={16} /></button>
      </div>
      <div className="readme-image-stage" ref={viewport} tabIndex={0}
        onKeyDown={e => {
          if (e.key === 'ArrowLeft') change(-1);
          if (e.key === 'ArrowRight') change(1);
        }}
        onWheel={e => { e.stopPropagation(); scale(e.deltaY > 0 ? 0.8 : 1.25); }}
        onDoubleClick={() => setZoom(1)}
        onPointerDown={e => {
          e.currentTarget.setPointerCapture(e.pointerId);
          pan.current = { x: e.clientX + e.currentTarget.scrollLeft, y: e.clientY + e.currentTarget.scrollTop };
        }}
        onPointerMove={e => {
          if (pan.current && e.buttons) e.currentTarget.scrollTo(pan.current.x - e.clientX, pan.current.y - e.clientY);
        }}
        onLostPointerCapture={() => { pan.current = null; }}>
        <img ref={displayed} draggable={false} src={image.currentSrc || image.src} alt={image.alt}
          style={{ width: zoom * 100 + '%', height: zoom * 100 + '%' }} />
      </div>
    </ModalShell>
  );
}
