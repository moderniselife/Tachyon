const input = document.getElementById('server');
const button = document.getElementById('go');
const error = document.getElementById('error');
const errorText = document.getElementById('error-text');

function showError(text) {
  errorText.textContent = text || '';
  error.hidden = !text;
}

showError(new URLSearchParams(location.search).get('message'));
window.tachyonDesktop.saved().then((s) => {
  if (s && !input.value) input.value = s;
});

// The saved server's posters on the left (blank tiles before a server is known).
window.tachyonDesktop.backdrop().then((posters) => {
  const wall = document.getElementById('wall');
  for (let c = 0; c < 4; c++) {
    const col = document.createElement('div');
    col.className = 'col';
    for (let r = 0; r < 3; r++) {
      if (posters.length) {
        const img = document.createElement('img');
        img.alt = '';
        img.src = posters[((c * 3 + r) * 7) % posters.length];
        col.appendChild(img);
      } else {
        col.appendChild(document.createElement('i'));
      }
    }
    wall.appendChild(col);
  }
});

document.getElementById('f').addEventListener('submit', async (e) => {
  e.preventDefault();
  button.disabled = true;
  button.textContent = 'Connecting…';
  showError('');
  const r = await window.tachyonDesktop.connect(input.value);
  if (r && r.error) {
    showError(r.error);
    button.disabled = false;
    button.textContent = 'Connect';
  }
});

// Your servers: switch to one (its own sign-in comes back), or remove it (signs out of that server only).
async function showKnown() {
  const { current, servers } = await window.tachyonDesktop.servers();
  const box = document.getElementById('known');
  const list = document.getElementById('known-list');
  list.textContent = '';
  box.hidden = servers.length === 0;
  for (const s of servers) {
    const row = document.createElement('div');
    row.style.cssText = 'display: flex; gap: 8px';
    const pick = document.createElement('button');
    pick.type = 'button';
    pick.textContent = s.replace(/^https?:\/\//, '') + (s === current ? '  (in use)' : '');
    pick.onclick = () => window.tachyonDesktop.switchTo(s);
    const del = document.createElement('button');
    del.type = 'button';
    del.textContent = 'Remove';
    del.onclick = async () => {
      if (!confirm('Remove ' + s + ' from this app? You are signed out of that server only.')) return;
      await window.tachyonDesktop.remove(s);
      showKnown();
    };
    row.append(pick, del);
    list.appendChild(row);
  }
}
showKnown();
