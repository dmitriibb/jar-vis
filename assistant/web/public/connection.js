// Accept a site, a reverse-proxy prefix, or its API base URL.
export function normalizeBackendURL(value, { desktop = false } = {}) {
  if (!value?.trim()) {
    if (desktop) throw new Error('Enter the HTTPS address of your Jarvis Server.');
    return '';
  }
  let url;
  try { url = new URL(value.trim()); } catch { throw new Error('Enter a valid Jarvis Server address.'); }
  if (!['http:', 'https:'].includes(url.protocol) || url.username || url.password || url.search || url.hash) throw new Error('Use an HTTP(S) address without credentials, a query or a fragment.');
  if (desktop && url.protocol !== 'https:') throw new Error('Jarvis Light needs trusted HTTPS for the connection and microphone.');
  url.pathname = url.pathname.replace(/\/+$/, '') + '/';
  if (!url.pathname.endsWith('/api/')) url.pathname += 'api/';
  return url.href;
}
export function apiEndpoint(address, route, pageURL) {
  if (!/^\/(?!\/)/.test(route)) throw new Error('Invalid API route.');
  return new URL(route.slice(1), address ? normalizeBackendURL(address) : new URL('api/', pageURL)).href;
}
export function websocketEndpoint(endpoint, ticket) {
  const url = new URL(endpoint);
  url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
  url.searchParams.set('ticket', ticket);
  return url.href;
}
