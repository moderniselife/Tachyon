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

// The page the buttons in the confirmation email open. The token rides after the "#" (no server sees it), and
// nothing happens until the button is pressed, so a mail scanner that opens the link cannot confirm or refuse for you.
export const CONFIRM_PAGE = `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Tachyon sign-in email</title>
<style>body{font:18px system-ui,sans-serif;margin:0;padding:24px;background:#0b0c10;color:#f2f3f5;max-width:30rem;margin-inline:auto}
button{font:inherit;padding:12px 14px;border-radius:12px;border:0;width:100%;box-sizing:border-box;margin-top:12px;background:#5eead4;color:#06201c;font-weight:600}p{color:#adb0b9}</style></head>
<body><h1 id="h">Tachyon sign-in email</h1><p id="p"></p><button id="b" type="button"></button><p id="m" role="status"></p>
<script>
var q=new URLSearchParams(location.hash.slice(1)),t=q.get('t')||'',a=q.get('a')==='deny'?'deny':'confirm';
var h=document.getElementById('h'),p=document.getElementById('p'),b=document.getElementById('b'),m=document.getElementById('m');
if(!/^[0-9a-f]{64}$/.test(t)){h.textContent='This link is not complete';p.textContent='Open it again from the email.';b.style.display='none'}
else if(a==='deny'){h.textContent='This was not me';p.textContent='The server will not be able to use this email to sign you in, and it will not be able to ask again for 30 days.';b.textContent='This was not me'}
else{h.textContent='Confirm this email';p.textContent='Confirm that this server may let you sign in with this email address.';b.textContent='Confirm'}
b.addEventListener('click',function(){b.disabled=true;
fetch('/v1/confirm',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({token:t,action:a})})
.then(function(r){return r.json()}).then(function(j){m.textContent=j.message||j.error||'Done.';if(j.ok)b.style.display='none';else b.disabled=false})
.catch(function(){m.textContent='Could not reach the relay. Try again.';b.disabled=false})});
</script></body></html>`;
