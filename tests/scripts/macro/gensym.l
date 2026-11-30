(do
  (defmacro twice [e] (with-gensyms [t] `(let [,t ,e] (+ ,t ,t))))
  (twice 21))
