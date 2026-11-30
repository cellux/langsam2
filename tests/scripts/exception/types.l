(list
  (try (throw (Exception :payload)) (catch e e))
  (deref (Exception :payload))
  (type (Exception 1)))
