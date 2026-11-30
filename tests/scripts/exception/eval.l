(do
  (def double (fn [x] (eval (list '* x 2))))
  (list (eval '(+ 1 2))
        (double 21)
        (try (eval '(throw 'deep)) (catch e e))))
