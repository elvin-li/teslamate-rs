import { useEffect, useState } from 'preact/hooks';
import { renderShareCardCanvas, ShareCardData } from '../lib/shareCard';
import { Lang, t } from '../lib/i18n';

interface Props {
  data: ShareCardData;
  filename: string;
  lang: Lang;
  onClose: () => void;
}

export function ShareCardModal({ data, filename, lang, onClose }: Props) {
  const [previewUrl, setPreviewUrl] = useState<string | null>(null);
  const [blob, setBlob] = useState<Blob | null>(null);
  const [canShare, setCanShare] = useState(false);

  const dataKey = JSON.stringify(data);
  useEffect(() => {
    let alive = true;
    let url: string | null = null;
    const canvas = renderShareCardCanvas(data);
    canvas.toBlob((b) => {
      if (!b) return;
      if (!alive) return;
      setBlob(b);
      url = URL.createObjectURL(b);
      setPreviewUrl(url);
      try {
        const file = new File([b], filename, { type: 'image/png' });
        setCanShare(
          typeof navigator !== 'undefined' &&
            typeof navigator.canShare === 'function' &&
            navigator.canShare({ files: [file] })
        );
      } catch {
        setCanShare(false);
      }
    }, 'image/png');
    return () => {
      alive = false;
      if (url) {
        URL.revokeObjectURL(url);
        url = null;
      }
    };
  }, [dataKey, filename]);

  function doDownload() {
    if (!previewUrl) return;
    const a = document.createElement('a');
    a.href = previewUrl;
    a.download = filename;
    a.click();
  }

  async function doShare() {
    if (!blob) return;
    try {
      const file = new File([blob], filename, { type: 'image/png' });
      await navigator.share({ files: [file], title: data.title });
    } catch {
      // User dismissed share sheet
    }
  }

  return (
    <div class="modal is-active tm-share-modal">
      <div class="modal-background" onClick={onClose} />
      <div class="modal-card" style={{ maxWidth: '460px' }}>
        <header class="modal-card-head py-3">
          <p class="modal-card-title is-size-6">{t(lang, 'share.title')}</p>
          <button type="button" class="delete" aria-label="close" onClick={onClose} />
        </header>
        <section class="modal-card-body has-text-centered p-3">
          {previewUrl ? (
            <img
              src={previewUrl}
              alt={data.title}
              style={{
                maxWidth: '100%',
                maxHeight: '62vh',
                width: 'auto',
                borderRadius: '12px',
                border: '1px solid var(--tm-border)',
              }}
            />
          ) : (
            <p class="is-size-7 has-text-grey py-6">{t(lang, 'common.loading')}</p>
          )}
        </section>
        <footer class="modal-card-foot py-2 is-justify-content-flex-end" style={{ gap: '0.5rem' }}>
          {canShare && (
            <button type="button" class="button is-small is-link is-light" onClick={doShare}>
              {t(lang, 'share.native')}
            </button>
          )}
          <button
            type="button"
            disabled={!previewUrl}
            class="button is-small is-link"
            onClick={doDownload}
          >
            {t(lang, 'share.download')}
          </button>
          <button type="button" class="button is-small" onClick={onClose}>
            {t(lang, 'common.close')}
          </button>
        </footer>
      </div>
    </div>
  );
}
