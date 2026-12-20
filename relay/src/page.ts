// The page a TV's QR code opens on a phone: type an email, get a link. The TV's sign-in code rides in
// the address after the "#", which a browser never sends to any server, so the relay does not see it.
export const TV_PAGE = `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Sign in to Tachyon</title>
<style>body{font:18px system-ui,sans-serif;margin:0;padding:24px;background:#0b0c10;color:#f2f3f5;max-width:30rem;margin-inline:auto}
input,button{font:inherit;padding:12px 14px;border-radius:12px;border:1px solid #3a3d46;width:100%;box-sizing:border-box;margin-top:12px}
input{background:#15171d;color:inherit}button{background:#5eead4;color:#06201c;border:0;font-weight:600}p{color:#adb0b9}</style></head>
<body><h1>Sign in to Tachyon</h1>
<p>Type your email. We send a link to your Tachyon server's sign-in; open it and your TV signs in.</p>
<form id="f"><input id="e" type="email" autocomplete="email" placeholder="you@example.com" required autofocus>
<button type="submit">Email me a sign-in link</button></form><p id="m" role="status"></p>
<script>
var code=(new URLSearchParams(location.hash.slice(1)).get('c')||'').toUpperCase();
document.getElementById('f').addEventListener('submit',function(ev){ev.preventDefault();
var b={email:document.getElementById('e').value};if(/^[A-Z0-9]{6}$/.test(code))b.pairCode=code;
fetch('/v1/signin',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify(b)})
.then(function(r){return r.json()}).then(function(j){document.getElementById('m').textContent=j.message||j.error||'Done.'})
.catch(function(){document.getElementById('m').textContent='Could not reach the relay. Try again.'})});
</script></body></html>`;
