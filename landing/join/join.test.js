// Run with:  node landing/join/join.test.js
const assert = require('assert');
const J = require('./join.js');
const j = J.parseJoin('#s=https%3A%2F%2Ftv.example.com%3A8443&c=abcd2345&n=Home%20%26%20Co');
assert.deepStrictEqual(j, { server: 'https://tv.example.com:8443', code: 'ABCD2345', name: 'Home & Co' });
assert.strictEqual(J.appLink(j), 'tachyon://join?s=https%3A%2F%2Ftv.example.com%3A8443&c=ABCD2345&n=Home%20%26%20Co');
assert.strictEqual(J.browserLink(j), 'https://tv.example.com:8443/invite/ABCD2345');
assert.strictEqual(J.parseJoin('#s=javascript:alert(1)&c=ABCD2345'), null);
assert.strictEqual(J.parseJoin('#s=http%3A%2F%2F10.0.0.2%3A8790&c=x'), null);
assert.strictEqual(J.parseJoin(''), null);
assert.strictEqual(J.parseJoin('#s=http%3A%2F%2F10.0.0.2%3A8790&c=ABCD2345').name, 'a Tachyon server');
assert.strictEqual(J.address('https://tv.example.com:8443/x?y=1'), 'tv.example.com:8443');
assert.strictEqual(J.address('http://user:pw@10.0.0.2:8790'), '10.0.0.2:8790');
console.log('ok');
