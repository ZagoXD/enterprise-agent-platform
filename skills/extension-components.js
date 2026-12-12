const ui = Object.freeze({
  text: (title, text) => ({ title, text, columns: [], rows: [] }),
  table: (title, columns, rows) => ({ title, columns, rows }),
  button: (id, label) => ({ id, label }),
  withButtons: (section, ...buttons) => ({ ...section, buttons }),
});
