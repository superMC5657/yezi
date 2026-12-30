import { Bird, Languages, List, Package, Plug } from 'lucide-react';
import type { Offer, Tone } from '../../services/api/plugins';

const GLYPHS = { languages: Languages, list: List, package: Package, plug: Plug, bird: Bird };

/** Colour identifies the plugin, so its name must always be next to the icon. */
export function PluginGlyph({ icon = 'package', tone, size = 'md' }: {
  icon?: Offer['icon']; tone?: Tone; size?: 'xs' | 'md' | 'lg';
}) {
  const Glyph = GLYPHS[icon] ?? Package;
  return <span className={`plugin-tile plugin-tile-${size}`} data-tone={tone} aria-hidden>
    <Glyph strokeWidth={size === 'xs' ? 2 : 1.7} />
  </span>;
}
