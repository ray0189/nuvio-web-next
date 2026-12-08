// Recovered method locations and evidence are documented in ../MECHANICS.md.
export function encodeAddonPathSegment(value) {
  return Array.from(new TextEncoder().encode(value), byte => {
    const c = String.fromCharCode(byte);
    return /[A-Za-z0-9._~-]/.test(c) ? c : '%' + byte.toString(16).toUpperCase().padStart(2, '0');
  }).join('');
}

export function encodeUnsafeHttpUrlCharacters(value) {
  return value.replace(/[\x00-\x20\x7f"<>\\^`{|}]/g, c => '%' + c.charCodeAt(0).toString(16).toUpperCase().padStart(2, '0'));
}

export function buildAddonResourceUrl(manifestUrl, resource, type, id, extra = '') {
  const split = manifestUrl.indexOf('?');
  const manifestPath = split < 0 ? manifestUrl : manifestUrl.slice(0, split);
  const query = split < 0 ? '' : manifestUrl.slice(split + 1);
  const base = encodeUnsafeHttpUrlCharacters(manifestPath.replace(/\/manifest\.json$/, ''));
  return encodeUnsafeHttpUrlCharacters(`${base}/${resource}/${type}/${encodeAddonPathSegment(id)}${extra ? '/' + extra : ''}.json${query.trim() ? '?' + query : ''}`);
}

export function buildCatalogUrl(manifestUrl, type, id, {search = '', genre = '', skip = 0} = {}) {
  const extras = [];
  if (search.trim()) extras.push('search=' + encodeAddonPathSegment(search));
  if (genre.trim()) extras.push('genre=' + encodeAddonPathSegment(genre));
  if (skip > 0) extras.push('skip=' + skip);
  return buildAddonResourceUrl(manifestUrl, 'catalog', type, id, extras.join('&'));
}

export const isShortPlaceholderDuration = durationMs => durationMs >= 1 && durationMs < 121000;
export const shouldStoreProgress = (positionMs, durationMs) => !isShortPlaceholderDuration(durationMs) && positionMs >= 1000;
export const isProgressComplete = (positionMs, durationMs, ended = false) =>
  !isShortPlaceholderDuration(durationMs) && (ended || (durationMs > 0 && positionMs / durationMs >= 0.9));

export function validateManifest(manifest) {
  for (const key of ['id', 'name', 'version']) {
    if (typeof manifest?.[key] !== 'string' || !manifest[key].trim()) throw new Error(`Manifest requires ${key}`);
  }
}
