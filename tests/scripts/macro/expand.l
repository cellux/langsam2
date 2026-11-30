(do
  (defmacro m [x] `(+ ,x 1))
  (defmacro w [x] `(m (* ,x 2)))
  (macroexpand '(w 3)))
