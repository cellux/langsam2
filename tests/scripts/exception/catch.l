(list
  (try (throw 'boom) (catch e e))
  (try (throw '(oops . "boom")) (catch (cons kind msg) (list kind msg)))
  (try (throw :a) (catch :b :no) (catch e (list :got e)))
  (try (get 5 0) (catch e (list (ex-kind e) (ex-message e)))))
