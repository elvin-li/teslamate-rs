/* Minimal Web Push Service Worker — intentionally no fetch interceptor */
self.addEventListener('push', function (event) {
  var data = { title: 'TeslaMate-RS', body: '', url: './#/', tag: 'tm-push' };
  try {
    if (event.data) {
      var parsed = event.data.json();
      if (parsed && typeof parsed === 'object') {
        data.title = parsed.title || data.title;
        data.body = parsed.body || '';
        data.url = parsed.url || data.url;
        data.tag = parsed.tag || data.tag;
      }
    }
  } catch (e) {
    try {
      data.body = event.data ? event.data.text() : '';
    } catch (_) {}
  }

  event.waitUntil(
    self.registration.showNotification(data.title, {
      body: data.body,
      tag: data.tag,
      icon: './favicon.svg',
      badge: './favicon.svg',
      data: { url: data.url },
    })
  );
});

self.addEventListener('notificationclick', function (event) {
  event.notification.close();
  var scopeUrl = (self.registration && self.registration.scope) || self.location.href;
  var rawTarget = (event.notification.data && event.notification.data.url) || './#/';
  var targetUrl = new URL('./#/', scopeUrl).href;
  try {
    var relTarget = typeof rawTarget === 'string' && rawTarget.startsWith('/')
      ? './' + rawTarget.replace(/^\/+/, '')
      : rawTarget;
    var parsedUrl = new URL(relTarget, scopeUrl);
    if (parsedUrl.origin === self.location.origin && parsedUrl.href.indexOf(scopeUrl) === 0) {
      targetUrl = parsedUrl.href;
    }
  } catch (_) {}
  event.waitUntil(
    self.clients.matchAll({ type: 'window', includeUncontrolled: true }).then(function (list) {
      for (var i = 0; i < list.length; i++) {
        var client = list[i];
        if ('focus' in client) {
          try {
            if ('navigate' in client && targetUrl) {
              client.navigate(targetUrl);
            }
          } catch (_) {}
          return client.focus();
        }
      }
      if (self.clients.openWindow) {
        return self.clients.openWindow(targetUrl);
      }
    })
  );
});
