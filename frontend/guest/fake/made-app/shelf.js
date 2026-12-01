// The bot's own script for "Book swap: next read" (style-guide.md section 5). One script, kwant.onState in, kwant.act
// out, text only through textContent, no style=, no innerHTML, no network. Works for both surfaces: the big screen
// document has no #add and no buttons, and never calls kwant.act.
(function () {
  function h(tag, cls, text) {
    var el = document.createElement(tag);
    if (cls) el.className = cls;
    if (text != null) el.textContent = String(text);
    return el;
  }
  function face(s, id) {
    var src = s.faces && s.faces[id];
    if (src) { var img = h('img', 'mface'); img.src = src; img.alt = ''; return img; }
    var p = (s.view.players || []).filter(function (x) { return x.id === id; })[0];
    return h('span', 'minit t' + (s.view.players || []).indexOf(p) % 8, p ? p.name.charAt(0) : '?');
  }
  function nameOf(s, id) {
    var p = (s.view.players || []).filter(function (x) { return x.id === id; })[0];
    return p ? p.name : 'Someone';
  }
  function team(s, id) {
    var i = (s.view.players || []).map(function (x) { return x.id; }).indexOf(id);
    return 't' + ((i < 0 ? 0 : i) % 8);
  }
  function plural(n, one, many) { return n + ' ' + (n === 1 ? one : many); }
  var $ = function (id) { return document.getElementById(id); };

  var state = null;
  kwant.onState(function (s) { state = s; draw(s); });

  function draw(s) {
    var shelf = s.view.collections.shelf, picks = s.view.collections.picks;
    var books = (shelf.rows || []).slice(), tally = picks.tally || {};
    var votes = 0, most = 0;
    books.forEach(function (b) { var n = tally[b.id] || 0; votes += n; if (n > most) most = n; });
    var mine = (picks.rows || []).filter(function (r) { return r.mine; })[0];
    var myPick = mine ? mine.values.pick : null;
    var lead = books.slice().sort(function (a, b) { return (tally[b.id] || 0) - (tally[a.id] || 0); })[0];

    // the shelf: one spine per book, its colour is who added it, its height is its votes
    var el = $('shelf');
    el.replaceChildren();
    books.forEach(function (b) {
      var n = tally[b.id] || 0, step = most ? Math.round((n / most) * 10) : 0;
      var book = h('div', 'book' + (lead && n === most && most > 0 ? ' lead' : '') + (b.id === myPick ? ' mine' : ''));
      book.appendChild(h('span', 'n', n));
      var spine = h('div', 'spine ' + team(s, b.owner) + ' v' + step);
      spine.appendChild(h('span', '', b.values.title));
      book.appendChild(spine);
      el.appendChild(book);
    });
    el.setAttribute('aria-label', books.length
      ? plural(books.length, 'book', 'books') + ' on the shelf. ' + (most ? lead.values.title + ' leads with ' + plural(most, 'vote', 'votes') + '.' : 'No votes yet.')
      : 'The shelf is empty.');
    $('empty').hidden = books.length > 0;
    $('tot').textContent = plural(books.length, 'book', 'books') + ' · ' + plural(votes, 'vote', 'votes');

    if (s.viewer === 'screen') return drawScreen(s, books, tally, most, lead, votes);

    // the add form: guest_many, up to 3 per guest
    var minec = books.filter(function (b) { return b.mine; }).length, left = 3 - minec;
    $('add').disabled = left <= 0 || shelf.locked;
    $('left').textContent = shelf.locked ? 'The shelf is closed.' : left > 0
      ? 'You can add ' + plural(left, 'more book', 'more books') + '.' : "You've added your 3 books.";

    // the vote board
    var board = $('board');
    board.replaceChildren();
    books.forEach(function (b) {
      var n = tally[b.id] || 0, on = b.id === myPick;
      var li = h('li', 'mopt-row' + (on ? ' on' : ''));
      var btn = h('button', 'mvote');
      btn.type = 'button';
      btn.setAttribute('aria-pressed', on ? 'true' : 'false');
      btn.disabled = !!picks.locked;
      btn.appendChild(face(s, b.owner));
      var t = h('span', 'mtext');
      t.appendChild(h('b', '', b.values.title));
      t.appendChild(h('small', '', (b.values.author ? b.values.author + ' · ' : '') + (b.mine ? 'you added it' : 'from ' + nameOf(s, b.owner))));
      btn.appendChild(t);
      btn.appendChild(h('span', 'mn', n));
      btn.addEventListener('click', function () { kwant.act('vote', { collection: 'picks', value: b.id }); });
      li.appendChild(btn);
      board.appendChild(li);
    });
    $('hint').textContent = picks.locked ? 'Voting is closed.' : myPick ? 'Tap another book to move your vote.' : 'Tap a book to vote for it.';
  }

  function drawScreen(s, books, tally, most, lead, votes) {
    var ad = $('adders');
    ad.replaceChildren();
    books.forEach(function (b) { var d = h('div'); d.appendChild(face(s, b.owner)); ad.appendChild(d); });
    $('leadtitle').textContent = most ? lead.values.title : 'No votes yet';
    $('leadby').textContent = most ? (lead.values.author || '') + (lead.values.author ? ' · ' : '') + 'from ' + nameOf(s, lead.owner) : 'Vote on your phone.';
    $('t-votes').textContent = most; $('t-books').textContent = books.length; $('t-all').textContent = votes;
    var list = $('newest');
    list.replaceChildren();
    books.slice(-2).reverse().forEach(function (b) {
      var li = h('li', 'mrow');
      li.appendChild(face(s, b.owner));
      var t = h('span', 'mtext', b.values.title);
      t.appendChild(h('small', '', 'from ' + nameOf(s, b.owner)));
      li.appendChild(t);
      list.appendChild(li);
    });
  }

  var add = $('add');
  if (add) add.addEventListener('click', function () {
    var title = $('title').value.trim(), author = $('author').value.trim();
    if (!title) { $('title').setAttribute('aria-invalid', 'true'); $('title-err').textContent = 'Type a title first.'; return; }
    $('title').removeAttribute('aria-invalid'); $('title-err').textContent = '';
    kwant.act('put', { collection: 'shelf', values: { title: title, author: author } });
    $('title').value = ''; $('author').value = '';
  });
})();
