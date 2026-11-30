(list
  (do (assert (= 1 1)) :ok)
  (try (assert (= 1 2)) (catch e (list (ex-kind e) (ex-message e)))))
