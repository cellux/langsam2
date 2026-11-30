(try
  (try (throw 'inner) (catch e (throw (cons 'wrapped e))))
  (catch e e))
