(defprotocol Sized2
  (size [x] :unknown))

(list (size 5) (do (extend-type Int Sized2 (size [x] :int)) (size 5)))
