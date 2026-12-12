const input = document.getElementById('server');
const button = document.getElementById('go');
const error = document.getElementById('error');

const message = new URLSearchParams(location.search).get('message');
if (message) error.textContent = message;
window.tachyonDesktop.saved().then((s) => {
  if (s && !input.value) input.value = s;
});

document.getElementById('f').addEventListener('submit', async (e) => {
  e.preventDefault();
  button.disabled = true;
  button.textContent = 'Connecting…';
  error.textContent = '';
  const r = await window.tachyonDesktop.connect(input.value);
  if (r && r.error) {
    error.textContent = r.error;
    button.disabled = false;
    button.textContent = 'Connect';
  }
});
