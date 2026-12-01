import { Apple, Check, Copy, Download, ExternalLink, Monitor, ShieldCheck, Terminal } from 'lucide-react';
import { useState } from 'react';
import { Button, ButtonLink } from '../components/Button';
import { SectionHeader } from '../components/SectionHeader';
import { NOFAP_ALT_DOWNLOAD_URLS, NOFAP_DOWNLOAD_URLS, NOFAP_MACOS_FIX_COMMAND, NOFAP_RELEASE_URL } from '../config';
import { useCopy } from '../i18n';

const ICONS = { macos: Apple, windows: Monitor, linux: Terminal } as const;

/** The standalone NoFap app: its own downloads from the shield-continuous release, next to ubiqX's. */
export function NoFap() {
  const { copy } = useCopy();
  const s = copy.nofap;
  const [copied, setCopied] = useState(false);

  const copyCommand = async () => {
    try {
      await navigator.clipboard.writeText(NOFAP_MACOS_FIX_COMMAND);
      setCopied(true);
      setTimeout(() => setCopied(false), 1800);
    } catch {
      /* the block is selectable anyway */
    }
  };

  return (
    <section id="nofap" className="container-site py-16 sm:py-24" aria-labelledby="nofap-title">
      <SectionHeader id="nofap-title" eyebrow={s.eyebrow} title={s.title} intro={s.intro} />

      <ul className="mt-10 grid gap-4 sm:grid-cols-2">
        {s.points.map((point) => (
          <li key={point.title} className="panel p-5">
            <ShieldCheck size={20} strokeWidth={1.75} className="text-volt" aria-hidden="true" />
            <h3 className="mt-3 text-base font-semibold">{point.title}</h3>
            <p className="mt-1 text-sm leading-6 text-ink-2">{point.text}</p>
          </li>
        ))}
      </ul>

      <ul className="mt-6 grid gap-4 sm:grid-cols-3">
        {s.os.map((os) => {
          const Icon = ICONS[os.id];
          const alt = os.id === 'linux' ? NOFAP_ALT_DOWNLOAD_URLS.linux : null;
          return (
            <li key={os.id} className="panel flex flex-col p-5">
              <Icon size={22} strokeWidth={1.75} className="text-ink-2" aria-hidden="true" />
              <h3 className="mt-4 text-base font-semibold">{os.name}</h3>
              <p className="mt-1 text-sm text-ink-2">{os.requires}</p>
              <div className="mt-5">
                <ButtonLink href={NOFAP_DOWNLOAD_URLS[os.id]} className="w-full" icon={<Download size={16} strokeWidth={1.75} aria-hidden="true" />}>
                  {os.cta}
                </ButtonLink>
                {alt && os.alt && (
                  <p className="mt-2 text-center text-xs text-ink-3">
                    <a href={alt} className="text-volt underline-offset-4 hover:underline" rel="noopener">
                      {os.alt}
                    </a>
                  </p>
                )}
              </div>
            </li>
          );
        })}
      </ul>

      <p className="mt-4 text-sm leading-6 text-ink">{s.already}</p>
      <p className="mt-2">
        <a href={NOFAP_RELEASE_URL} className="inline-flex items-center gap-1.5 text-sm text-volt underline-offset-4 hover:underline" rel="noopener">
          {s.releases}
          <ExternalLink size={14} strokeWidth={1.75} aria-hidden="true" />
        </a>
      </p>

      <div className="panel-raised mt-8 grid gap-6 p-5 sm:p-7 lg:grid-cols-2">
        <div className="min-w-0">
          <p className="text-sm leading-6 text-ink-2">{s.macos}</p>
          <pre className="mt-3 rounded-control border border-line bg-canvas p-4 font-mono text-[12px] leading-6 whitespace-pre-wrap break-all text-ink">
            <code>{NOFAP_MACOS_FIX_COMMAND}</code>
          </pre>
          <div className="mt-2 flex sm:justify-end">
            <Button variant="secondary" className="w-full sm:w-auto" onClick={() => void copyCommand()} icon={copied ? <Check size={14} strokeWidth={2} className="text-signal" aria-hidden="true" /> : <Copy size={14} strokeWidth={1.75} aria-hidden="true" />}>
              {copied ? s.copied : s.copy}
            </Button>
          </div>
        </div>
        <div className="flex min-w-0 flex-col gap-3 text-sm leading-6 text-ink-2">
          <p>{s.windows}</p>
          <p>{s.linux}</p>
          <p className="text-ink-3">{s.care}</p>
        </div>
      </div>
    </section>
  );
}
