import { formatSize, type SpaceFile } from '../../lib/spaces';
import { t } from '../../lib/i18n';

export { formatSize };

export interface FileCardProps {
  file: SpaceFile;
  error: string | null;
  savedAs: string | null;
  /** Absent when the space is closed to me: a file I don't have can't be fetched any more, so there is no Get file button. */
  onGet?: () => void;
  onSave: () => void;
}

/** A file in a message. It only ever offers Get file and Save to Downloads: nothing opens or previews a file. */
export function FileCard({ file, error, savedAs, onGet, onSave }: FileCardProps) {
  return (
    <div className="ck-spaces-file">
      <p className="ck-spaces-file-name">{file.name} · {formatSize(file.size)}</p>
      {file.state === 'getting' ? (
        <p className="ck-spaces-hint" role="status">{t('Getting file… {percent}%', { percent: file.percent })}</p>
      ) : file.have ? (
        <button type="button" className="ck-spaces-btn" onClick={onSave}>{t('Save to Downloads')}</button>
      ) : onGet ? (
        <button type="button" className="ck-spaces-btn" onClick={onGet}>{t('Get file')}</button>
      ) : null}
      {savedAs && <p className="ck-spaces-hint" role="status">{t('Saved to Downloads as {name}.', { name: savedAs })}</p>}
      {file.have && !savedAs && <p className="ck-spaces-hint">{t('This computer keeps files for 90 days, up to 200 MB per space. Save a copy to keep this one.')}</p>}
      {error && <p className="ck-spaces-hint is-error" role="alert">{error}</p>}
      <p className="ck-spaces-hint">{t('Files from other people can be harmful. Only open files you expect.')}</p>
    </div>
  );
}
